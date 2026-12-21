//! C5: stale token cleanup success must synchronize readiness without
//! polluting the successor request, and retry/reload must rebuild a view.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use crate::browser::view_transport::{
    MockTransport, TransportCall, ViewTransport, install_test_transport,
};

fn create_ready_tab(h: &Harness, lease: &LeaseRef, url: &str) -> (String, u64) {
    let created = h.apply(
        "main",
        lease,
        BrowserAction::Create {
            url: Some(url.into()),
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
    for event in [
        DriverEvent::LoadStarted {
            tab_id: tab_id.clone(),
            url: url.into(),
            is_main_frame: true,
            method: Some("GET".into()),
            user_gesture: true,
            is_redirect: false,
        },
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: url.into(),
        },
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: url.into(),
        },
    ] {
        h.drive_from(Some(epoch), event);
    }
    assert_eq!(
        h.tab("main", lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
    (tab_id, epoch)
}

#[test]
fn stale_cleanup_success_clears_readiness_and_retry_navigate_rebuilds() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let (tab_id, epoch1) = create_ready_tab(&h, &lease, "https://example.org/page");
    let transport = MockTransport::new(true);
    transport.hold(&[tab_id.as_str()]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 7);
    install_test_transport(&h.service, transport.clone());
    {
        let mut inner = h.service.lock();
        let (g, t) = inner.session.locate_tab(&tab_id).unwrap();
        inner.session.groups[g].tabs[t].view_ready = true;
        inner.test_navigate_failure =
            Some(BrowserError::new(ErrorCode::Unavailable, true).detail("dispatch-timeout"));
    }
    // E rejection queued > Core advances epoch to B > driver.navigate fails
    // before reaching native; the safe B target is preserved.
    let failed = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert!(failed.accepted);
    let epoch2 = h.view_epoch(&tab_id);
    assert!(epoch2 > epoch1);
    let after_fail = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(after_fail.phase, TabPhase::Failed);
    assert_eq!(
        after_fail
            .error
            .as_ref()
            .and_then(|e| e.detail_id.as_deref()),
        Some("dispatch-timeout")
    );
    assert_eq!(
        after_fail.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);

    // Stale token cleanup succeeds and destroys the only live old view.
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert!(
        transport
            .calls()
            .contains(&TransportCall::DestroyView(tab_id.clone()))
    );
    assert!(!transport.held.lock().unwrap().contains(&tab_id));
    let cleaned = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(cleaned.phase, TabPhase::Failed);
    assert_eq!(
        cleaned.error.as_ref().and_then(|e| e.detail_id.as_deref()),
        Some("dispatch-timeout")
    );
    assert_eq!(
        cleaned.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert_eq!(h.view_epoch(&tab_id), epoch2);
    assert!(!h.service.lock().session.tab(&tab_id).unwrap().view_ready);

    // Next explicit Navigate takes the new-view ensure path and receives the
    // new generation's events.
    {
        let mut inner = h.service.lock();
        inner.session.load_schedule.test_ensure_success = true;
        inner.session.load_schedule.test_loads.clear();
    }
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert!(retried.accepted);
    let loads = h.service.lock().session.load_schedule.test_loads.clone();
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0].url, "https://example.org/safe");
    let epoch3 = h.view_epoch(&tab_id);
    assert!(epoch3 > epoch2);
    let retrying = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(retrying.phase, TabPhase::Loading);
    assert_eq!(
        retrying.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert!(retrying.error.is_none());
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
}

#[test]
fn quarantined_reload_failure_rebuilds_only_safe_get() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let (tab_id, _) = create_ready_tab(&h, &lease, "https://example.org/page");
    {
        let mut inner = h.service.lock();
        let (g, t) = inner.session.locate_tab(&tab_id).unwrap();
        inner.session.groups[g].tabs[t].view_ready = true;
        inner.test_reload_failure =
            Some(BrowserError::new(ErrorCode::Unavailable, true).detail("view-quarantined"));
        inner.session.load_schedule.test_ensure_success = true;
        inner.session.load_schedule.test_loads.clear();
    }
    let reloaded = h.apply(
        "main",
        &lease,
        BrowserAction::Reload {
            tab_id: tab_id.clone(),
        },
    );
    assert!(reloaded.accepted);
    let loads = h.service.lock().session.load_schedule.test_loads.clone();
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0].url, "https://example.org/page");
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Loading);
    assert_eq!(tab.pending_url.as_deref(), Some("https://example.org/page"));
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);
}

#[test]
fn stale_cleanup_timeout_preserves_state_and_reload_rebuilds_after_quarantine() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let (tab_id, epoch1) = create_ready_tab(&h, &lease, "https://example.org/page");
    let transport = MockTransport::new(true);
    transport.hold(&[tab_id.as_str()]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 7);
    install_test_transport(&h.service, transport.clone());
    {
        let mut inner = h.service.lock();
        let (g, t) = inner.session.locate_tab(&tab_id).unwrap();
        inner.session.groups[g].tabs[t].view_ready = true;
        inner.test_navigate_failure =
            Some(BrowserError::new(ErrorCode::Unavailable, true).detail("dispatch-timeout"));
    }
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Navigate {
                tab_id: tab_id.clone(),
                url: "https://example.org/safe".into(),
            },
        )
        .accepted
    );
    let epoch2 = h.view_epoch(&tab_id);
    transport.fail_next_destroy("ui-thread-timeout");
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    // Stale cleanup timeout is fail-closed: readiness and B target remain.
    let after = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(after.phase, TabPhase::Failed);
    assert_eq!(
        after.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert_eq!(h.view_epoch(&tab_id), epoch2);
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);
    assert!(transport.held.lock().unwrap().contains(&tab_id));

    // Reload sees the quarantined view error and rebuilds the safe GET target.
    {
        let mut inner = h.service.lock();
        inner.test_reload_failure =
            Some(BrowserError::new(ErrorCode::Unavailable, true).detail("view-quarantined"));
        inner.session.load_schedule.test_ensure_success = true;
        inner.session.load_schedule.test_loads.clear();
    }
    let reloaded = h.apply(
        "main",
        &lease,
        BrowserAction::Reload {
            tab_id: tab_id.clone(),
        },
    );
    assert!(reloaded.accepted);
    let loads = h.service.lock().session.load_schedule.test_loads.clone();
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0].url, "https://example.org/page");
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);
}

#[test]
fn stale_cleanup_timeout_late_destroy_and_browser_navigate_retry_rebuilds_b() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let (tab_id, epoch1) = create_ready_tab(&h, &lease, "https://example.org/page");
    let transport = MockTransport::new(true);
    transport.hold(&[tab_id.as_str()]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 7);
    install_test_transport(&h.service, transport.clone());
    {
        let mut inner = h.service.lock();
        let (g, t) = inner.session.locate_tab(&tab_id).unwrap();
        inner.session.groups[g].tabs[t].view_ready = true;
        inner.test_navigate_failure =
            Some(BrowserError::new(ErrorCode::Unavailable, true).detail("dispatch-timeout"));
    }
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Navigate {
                tab_id: tab_id.clone(),
                url: "https://example.org/safe".into(),
            },
        )
        .accepted
    );
    let epoch2 = h.view_epoch(&tab_id);
    // Stale cleanup dispatch times out: Core cannot confirm destruction.
    transport.fail_next_destroy("ui-thread-timeout");
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);
    // The queued native cleanup eventually destroys old A after the timeout.
    transport.destroy_view(&tab_id);
    assert!(!transport.held.lock().unwrap().contains(&tab_id));
    // BrowserSurface failed-error Retry issues BrowserAction::Navigate to B.
    // Driver reports the missing view; the same safe Navigate rebuilds once.
    {
        let mut inner = h.service.lock();
        inner.test_navigate_failure =
            Some(BrowserError::new(ErrorCode::Unavailable, true).detail("tab"));
        inner.session.load_schedule.test_ensure_success = true;
        inner.session.load_schedule.test_loads.clear();
    }
    let retry = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert!(retry.accepted);
    assert_eq!(retry.result.unwrap()["ok"], true);
    let loads = h.service.lock().session.load_schedule.test_loads.clone();
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0].url, "https://example.org/safe");
    let epoch3 = h.view_epoch(&tab_id);
    assert!(epoch3 > epoch2);
    let retrying = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(retrying.phase, TabPhase::Loading);
    assert_eq!(
        retrying.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert!(retrying.error.is_none());
    assert!(h.service.lock().session.tab(&tab_id).unwrap().view_ready);

    // A late old cleanup after the real successor B view exists must not
    // destroy B or mutate its Loading state.
    transport.hold(&[tab_id.as_str()]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 8);
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert!(transport.held.lock().unwrap().contains(&tab_id));
    let still = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(still.phase, TabPhase::Loading);
    assert_eq!(h.view_epoch(&tab_id), epoch3);
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
}
