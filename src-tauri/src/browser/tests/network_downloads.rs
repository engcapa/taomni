//! R03 service-layer test: gate close pauses active downloads and resume/retry
//! respects the same fail-closed network admission.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::{Driver, DriverEvent};
use crate::browser::model::*;
use crate::browser::preferences::{self, PreferencesWriteOutcome};
use crate::browser::service::RouteState;
use crate::proxy::AppProxyConfig;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn attach_driver(h: &Harness) {
    h.service.lock().driver = Some(Arc::new(Driver::new(h.paths.clone())));
}

fn app_proxy_config_path(h: &Harness) -> std::path::PathBuf {
    let path = h.dir.path().join("config").join("proxy.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    h.service.lock().app_proxy_path = Some(path.clone());
    path
}

fn write_app_proxy(path: &std::path::Path, config: &AppProxyConfig) {
    let path = path.to_path_buf();
    config.save(&path).unwrap();
}

fn write_prefs(h: &Harness, mutate: impl FnOnce(&mut BrowserPreferences)) {
    let mut prefs = preferences::read_preferences(&h.db).unwrap();
    mutate(&mut prefs);
    let outcome = preferences::write_preferences(&h.db, prefs.revision, &prefs).unwrap();
    assert!(matches!(outcome, PreferencesWriteOutcome::Accepted(_)));
}

fn task_state(h: &Harness, lease: &LeaseRef, task_id: &str) -> Option<DownloadTask> {
    let snapshot = h.snapshot("main", lease);
    snapshot
        .downloads
        .into_iter()
        .find(|task| task.id == task_id)
}

fn wait_for_task(
    h: &Harness,
    lease: &LeaseRef,
    task_id: &str,
    timeout: Duration,
    mut pred: impl FnMut(&DownloadTask) -> bool,
) -> DownloadTask {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(task) = task_state(h, lease, task_id) {
            if pred(&task) {
                return task;
            }
        }
        assert!(
            Instant::now() < deadline,
            "download task did not reach expected state"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Local controlled server: the first connection returns headers and holds the
/// body open (an active download); later connections return a small full body.
fn spawn_slow_server() -> (u16, Arc<AtomicUsize>, std::sync::mpsc::Sender<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let release = Arc::new(std::sync::Mutex::new(Some(release_rx)));
    let accept_count = Arc::clone(&accepts);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let n = accept_count.fetch_add(1, Ordering::SeqCst);
            let release = Arc::clone(&release);
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = stream.read(&mut buf);
                let head = "HTTP/1.1 200 OK\r\nContent-Length: 64\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.flush();
                if n == 0 {
                    let guard = release.lock().unwrap();
                    if let Some(rx) = guard.as_ref() {
                        let _ = rx.recv_timeout(Duration::from_secs(8));
                    }
                } else {
                    let _ = stream.write_all(&vec![b'x'; 64]);
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                }
            });
        }
    });
    (port, accepts, release_tx)
}

#[test]
fn gate_pauses_active_downloads_and_resume_fails_closed_until_retry() {
    let (port, accepts, _release) = spawn_slow_server();
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &AppProxyConfig::default());
    write_prefs(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "app".into();
    });
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, "https://example.org/file", "File");
    assert!(matches!(h.service.lock().route, RouteState::Ready(_)));

    // A managed GET offer for the controlled local server.
    h.drive(DriverEvent::DownloadRequested {
        tab_id: tab_id.clone(),
        url: format!("http://127.0.0.1:{port}/file.bin"),
        method: "GET".into(),
        suggested_name: "file.bin".into(),
        size: None,
        mime: Some("application/octet-stream".into()),
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::ManagedGet,
        final_url: Some(format!("http://127.0.0.1:{port}/file.bin")),
        status: Some(200),
        engine_transfer_id: None,
    });
    let snapshot = h.snapshot("main", &lease);
    let offer = snapshot.offers.first().cloned().expect("download offer");
    let downloads_dir = h.dir.path().join("downloads");
    std::fs::create_dir_all(&downloads_dir).unwrap();
    let target = downloads_dir.join("file.bin");
    let chosen = h.apply(
        "main",
        &lease,
        BrowserAction::DownloadChoose {
            offer_id: offer.offer_id.clone(),
            path: Some(target.to_string_lossy().to_string()),
            overwrite: Some(false),
        },
    );
    assert!(chosen.accepted);
    let task_id = h.snapshot("main", &lease).downloads[0].id.clone();

    // Wait until the worker is actively downloading from the old route.
    wait_for_task(&h, &lease, &task_id, Duration::from_secs(8), |task| {
        matches!(
            task.state,
            DownloadState::Connecting | DownloadState::Downloading
        )
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    while accepts.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "download did not reach the controlled server"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // App proxy becomes invalid: gate closes, active download is paused and
    // marked routeChanged; nothing keeps streaming on the old route.
    std::fs::write(&app_path, "not json").unwrap();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(h.service.download_proxy().is_err());
    let paused = wait_for_task(&h, &lease, &task_id, Duration::from_secs(8), |task| {
        task.state == DownloadState::Paused
    });
    assert!(
        paused.route_changed,
        "paused task must be marked route-changed"
    );
    let accepts_after_pause = accepts.load(Ordering::SeqCst);
    assert_eq!(
        accepts_after_pause, 1,
        "no new connection during gate close"
    );

    // Resume while the gate is closed fails closed: task goes to Failed with
    // PROXY_FAILED and the server observes no new request.
    let resume = h.apply(
        "main",
        &lease,
        BrowserAction::DownloadResume {
            task_id: task_id.clone(),
        },
    );
    assert!(
        resume.accepted,
        "resume action accepted; worker fails closed"
    );
    let failed = wait_for_task(&h, &lease, &task_id, Duration::from_secs(8), |task| {
        task.state == DownloadState::Failed
    });
    let error = failed.error.expect("failed task error");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("app-proxy-config"));
    assert!(error.retryable);
    assert_eq!(
        accepts.load(Ordering::SeqCst),
        1,
        "resume under a closed gate must not connect"
    );

    // Fix the route; retry only succeeds after the user explicitly retries,
    // and the request goes through the newly confirmed route (direct).
    write_app_proxy(&app_path, &AppProxyConfig::default());
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(h.service.download_proxy().is_ok());
    let retry = h.apply(
        "main",
        &lease,
        BrowserAction::DownloadRetry {
            task_id: task_id.clone(),
        },
    );
    assert!(retry.accepted);
    if let Some(decision) = h
        .snapshot("main", &lease)
        .decisions
        .iter()
        .find(|d| d.kind == "route")
    {
        assert_eq!(
            accepts.load(Ordering::SeqCst),
            1,
            "new route cannot send until approved"
        );
        assert!(
            h.apply(
                "main",
                &lease,
                BrowserAction::DownloadAnswer {
                    decision_id: decision.decision_id.clone(),
                    choice: "use-route".into()
                }
            )
            .accepted
        );
    }

    let completed = wait_for_task(&h, &lease, &task_id, Duration::from_secs(10), |task| {
        task.state == DownloadState::Completed
    });
    assert_eq!(completed.received_bytes, 64);
    assert!(
        accepts.load(Ordering::SeqCst) >= 2,
        "retry must use the new route"
    );
    assert_eq!(std::fs::read(&target).unwrap(), vec![b'x'; 64]);
}
