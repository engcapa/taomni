//! Native transport checks use loopback only, behind an explicit hosted gate.
use super::*;
use axum::{
    Router,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Trace(Mutex<Vec<(u64, bool)>>);
impl Monitor for Trace {
    fn progress(&self, step: Step, bytes: u64, restarted: bool) {
        if matches!(step, Step::Downloading) {
            self.0.lock().unwrap().push((bytes, restarted));
        }
    }
}

#[tokio::test]
#[ignore = "requires hosted native networking and disposable files"]
async fn native_agent_model_resume_restart_deny_redirect_and_cancel() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let server = Router::new().route(
        "/model",
        get(move |headers: HeaderMap| {
            let step = count.fetch_add(1, Ordering::SeqCst);
            async move {
                assert_eq!(headers[header::ACCEPT_ENCODING], "identity");
                assert_eq!(headers[header::RANGE], "bytes=3-");
                match step {
                    0 => (
                        StatusCode::PARTIAL_CONTENT,
                        [(header::CONTENT_RANGE, "bytes 3-5/6")],
                        "def",
                    )
                        .into_response(),
                    1 => (StatusCode::OK, "abcdef").into_response(),
                    2 => (
                        StatusCode::PARTIAL_CONTENT,
                        [(header::CONTENT_RANGE, "bytes 3-6/7")],
                        "defg",
                    )
                        .into_response(),
                    3 => (
                        StatusCode::FOUND,
                        [(header::LOCATION, "https://blocked.invalid/")],
                    )
                        .into_response(),
                    4 => {
                        tokio::time::sleep(Duration::from_secs(15)).await;
                        (StatusCode::OK, "abcdef").into_response()
                    }
                    _ => panic!("unexpected retry"),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/model", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let digest = hex::encode(Sha256::digest(b"abcdef"));
    for index in 0..5 {
        let (_tmp, _owner, folder) = fixture();
        let dest = folder.path(first(), true);
        let partial = folder.path(first(), false);
        write(&partial, b"abc");
        let spec = Download {
            url: &url,
            dest_path: &dest,
            partial_path: &partial,
            expected_sha256: &digest,
            expected_bytes: Some(6),
        };
        let monitor = Trace::default();
        let flag = Arc::new(AtomicBool::new(false));
        if index == 4 {
            let flag = flag.clone();
            let calls = calls.clone();
            tokio::spawn(async move {
                while calls.load(Ordering::SeqCst) != 5 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                flag.store(true, Ordering::Release);
            });
        }
        let receipt = tokio::time::timeout(
            Duration::from_secs(3),
            transfer(spec, &client, &flag, &monitor),
        )
        .await
        .unwrap();
        if index < 2 {
            let receipt = receipt.unwrap();
            assert_eq!(receipt.resumed_from_bytes, if index == 0 { 3 } else { 0 });
            assert_eq!(receipt.restarted_from_zero, index == 1);
            assert!(monitor.0.lock().unwrap().contains(&(6, index == 1)));
            assert_eq!(fs::read(dest).unwrap(), b"abcdef");
            assert!(!partial.exists());
        } else {
            assert_eq!(
                receipt.unwrap_err().message_key,
                [
                    "orch.error.invalidContentRange",
                    "orch.error.downloadRedirect",
                    "orch.error.downloadCancelled"
                ][index - 2]
            );
            assert_eq!(fs::read(partial).unwrap(), b"abc");
            assert!(!dest.exists());
        }
    }
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    task.abort();
}
