//! C6: stale/discarded initial EngineManaged DownloadRequested must abort the
//! native capture unless the transfer is already an accepted offer/task.

use super::harness::{Harness, LeaseRef};
use crate::browser::download::DownloadManager;
use crate::browser::download::DownloadRequest;
use crate::browser::download::engine::EngineHooks;
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use std::sync::Arc;

fn engine_event(tab_id: &str, transfer_id: &str) -> DriverEvent {
    DriverEvent::DownloadRequested {
        tab_id: tab_id.to_string(),
        url: "https://example.org/private/file.bin".into(),
        method: "GET".into(),
        suggested_name: "file.bin".into(),
        size: Some(4),
        mime: Some("application/octet-stream".into()),
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::EngineManaged,
        final_url: Some("https://example.org/private/file.bin".into()),
        status: Some(200),
        engine_transfer_id: Some(transfer_id.to_string()),
    }
}

fn manager_with_fake_engine(paths: crate::runtime::paths::ProfilePaths) -> Arc<DownloadManager> {
    let manager = Arc::new(DownloadManager::new(paths));
    manager.attach_engine(EngineHooks {
            accept: Arc::new(|_| Ok(())),
        status: Arc::new(|_| {
            Ok(EngineDownloadStatus {
                state: EngineDownloadState::Unknown,
                received_bytes: 0,
                total_bytes: None,
                failure: None,
            })
        }),
        cancel: Arc::new(|_| Ok(())),
    });
    manager
}

#[test]
fn stale_initial_engine_event_aborts_capture_without_offer() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/page".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let epoch = h.view_epoch(&tab_id);
    let manager = manager_with_fake_engine(h.paths.clone());
    h.service.lock().download = Some(Arc::clone(&manager));
    h.drive_from(
        Some(epoch.saturating_add(50)),
        engine_event(&tab_id, "capture-stale-1"),
    );
    assert_eq!(
        h.service.lock().test_engine_cancels,
        vec!["capture-stale-1".to_string()]
    );
    let (_, offers, _) = manager.snapshot();
    assert!(offers.is_empty(), "no offer may be created for stale event");
    assert!(
        h.events()
            .iter()
            .all(|event| !event.name.contains("download"))
    );
}

#[test]
fn stale_duplicate_event_does_not_cancel_accepted_engine_offer() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/page".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let epoch = h.view_epoch(&tab_id);
    let manager = manager_with_fake_engine(h.paths.clone());
    let offer = manager
        .create_offer(
            DownloadRequest {
                tab_id: tab_id.clone(),
                url: "https://example.org/private/file.bin".into(),
                method: "GET".into(),
                suggested_name: "file.bin".into(),
                size: Some(4),
                mime: Some("application/octet-stream".into()),
                etag: None,
                last_modified: None,
                digest_sha256: None,
                transport: DownloadTransport::EngineManaged,
                final_url: Some("https://example.org/private/file.bin".into()),
                status: Some(200),
                engine_transfer_id: Some("capture-known-1".into()),
                route_version: None,
            },
            "main",
        )
        .unwrap()
        .expect("offer");
    h.service.lock().download = Some(Arc::clone(&manager));
    // Duplicate event with a stale epoch must not abort the accepted transfer.
    h.drive_from(
        Some(epoch.saturating_add(50)),
        engine_event(&tab_id, "capture-known-1"),
    );
    assert!(h.service.lock().test_engine_cancels.is_empty());
    let (_, offers, _) = manager.snapshot();
    assert!(
        offers
            .iter()
            .any(|existing| existing.offer_id == offer.offer_id)
    );
}

#[test]
fn closed_tab_engine_event_aborts_unaccepted_capture_without_offer() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/page".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let manager = manager_with_fake_engine(h.paths.clone());
    h.service.lock().download = Some(Arc::clone(&manager));
    h.drive_from(None, engine_event("closed-tab", "capture-closed-1"));
    assert_eq!(
        h.service.lock().test_engine_cancels,
        vec!["capture-closed-1".to_string()]
    );
    assert!(manager.snapshot().1.is_empty());
    // Closing the existing tab's epoch-mismatched event also aborts only its
    // unaccepted transfer id, without touching the other tab state.
    let epoch = h.view_epoch(&tab_id);
    h.drive_from(
        Some(epoch.saturating_add(10)),
        engine_event(&tab_id, "capture-stale-tab-1"),
    );
    assert!(
        h.service
            .lock()
            .test_engine_cancels
            .contains(&"capture-stale-tab-1".to_string())
    );
    assert!(manager.snapshot().1.is_empty());
}

#[test]
fn native_download_binding_survives_navigation_but_revokes_on_owner_route_or_view_change() {
    use crate::browser::download::origin::NativeDownloadBinding;
    use crate::browser::driver::{DocumentGuard, Driver};
    use crate::browser::platform::navigation::ViewOrigin;

    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab = h
        .apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: Some("https://example.org/page".into()),
                active: Some(true),
                pinned: None,
                background: None,
            },
        )
        .result
        .unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let manager = manager_with_fake_engine(h.paths.clone());
    let driver = Arc::new(Driver::new(h.paths.clone()));
    let driver_id = driver.download_driver_id();
    let route_key = {
        let mut inner = h.service.lock();
        let route = inner.admit_network().expect("ready test route");
        inner.driver = Some(driver);
        inner.download = Some(Arc::clone(&manager));
        NativeDownloadBinding::route_key(&route)
    };
    let mut guard = DocumentGuard::default();
    guard.bind_download(driver_id, 1, &tab, "main", route_key.clone());
    let origin = ViewOrigin::download(guard.download_binding().unwrap());
    // Same actual view remains live across document navigation/epoch change;
    // there is no claimed document ID and no replay of engine-owned response.
    guard.begin_web();
    assert_eq!(origin.navigation_id, None);
    h.drive_from(
        Some(h.view_epoch(&tab) + 1),
        origin.wrap_download(engine_event(&tab, "capture-bound-1")),
    );
    assert_eq!(manager.snapshot().1.len(), 1);

    let wrong_owner = ViewOrigin::download(NativeDownloadBinding::new(
        driver_id,
        2,
        &tab,
        "other",
        route_key.clone(),
    ));
    let wrong_route = ViewOrigin::download(NativeDownloadBinding::new(
        driver_id,
        3,
        &tab,
        "main",
        "direct:stale".into(),
    ));
    let wrong_driver = ViewOrigin::download(NativeDownloadBinding::new(
        driver_id + 1,
        4,
        &tab,
        "main",
        route_key.clone(),
    ));
    for (n, invalid) in [wrong_owner, wrong_route, wrong_driver]
        .into_iter()
        .enumerate()
    {
        h.drive_from(
            None,
            invalid.wrap_download(engine_event(&tab, &format!("capture-invalid-{n}"))),
        );
    }
    guard.transfer_download_owner("other");
    h.drive_from(
        None,
        origin.wrap_download(engine_event(&tab, "capture-old-owner")),
    );
    // Duplicate of an already accepted transfer must never be destroyed.
    h.drive_from(
        None,
        origin.wrap_download(engine_event(&tab, "capture-bound-1")),
    );
    let mut successor = DocumentGuard::default();
    successor.bind_download(driver_id, 5, &tab, "main", route_key);
    let new_origin = ViewOrigin::download(successor.download_binding().unwrap());
    successor.quarantine();
    h.drive_from(
        None,
        new_origin.wrap_download(engine_event(&tab, "capture-quarantined")),
    );
    assert_eq!(manager.snapshot().1.len(), 1);
    let inner = h.service.lock();
    assert_eq!(
        inner.test_engine_cancels,
        vec![
            "capture-invalid-0",
            "capture-invalid-1",
            "capture-invalid-2",
            "capture-old-owner",
            "capture-quarantined"
        ]
    );
}
