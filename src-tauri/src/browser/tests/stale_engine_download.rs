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
