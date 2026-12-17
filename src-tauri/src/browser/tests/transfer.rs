//! Cross-window transfer Core tests (design §4.2, contract §2/§10.4).
//!
//! Original R05 coverage: target layout commit, exclusive ownership, abort,
//! timeout, merge-back wait/system close, unexpected destruction recovery.

use super::guard_support::*;
use super::harness::{Harness, LeaseRef};
use crate::browser::model::*;
use crate::browser::store::now_ms;

struct DetachedFixture {
    h: Harness,
    main_lease: LeaseRef,
    target_window: String,
    target_lease: LeaseRef,
    t1: String,
    t2: String,
    t3: String,
}

/// Main window with three loaded tabs; t2 moved to a detached window that has
/// mounted and measured (committed).
fn detached_fixture() -> DetachedFixture {
    let h = Harness::new();
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let t3 = h.open_url(&main_lease, "https://example.org/three", "Three");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    assert!(prepared.accepted, "prepare failed: {prepared:?}");
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let target_mount = h.open_window(&target_window, "mount-det", Some(&transfer_id));
    let target_lease = LeaseRef::from_mount(&target_mount);
    let committed = h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1));
    assert!(committed.accepted);
    h.events();
    DetachedFixture {
        h,
        main_lease,
        target_window,
        target_lease,
        t1,
        t2,
        t3,
    }
}

#[test]
fn detached_transfer_commits_on_target_layout_and_emits_both_windows() {
    let h = Harness::new();
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let t3 = h.open_url(&main_lease, "https://example.org/three", "Three");
    h.events();
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    assert!(prepared.accepted);
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let target_group = value["targetGroupId"].as_str().unwrap().to_string();
    assert!(target_window.starts_with("browser-"));
    assert!(target_group.starts_with("grp-"));

    // The selected tab is locked while the transfer is pending.
    for action in [
        BrowserAction::Close { tab_id: t2.clone() },
        BrowserAction::Select { tab_id: t2.clone() },
        BrowserAction::Navigate {
            tab_id: t2.clone(),
            url: "https://example.org/x".into(),
        },
    ] {
        let error = h.apply_err("main", &main_lease, action);
        assert_eq!(error.code, ErrorCode::StaleOwner);
        assert_eq!(error.detail_id.as_deref(), Some("transfer-locked"));
    }

    // Target opens: mounted but not measured yet → no commit.
    let target_mount = h.open_window(&target_window, "mount-det", Some(&transfer_id));
    assert_eq!(target_mount.group_id, target_group);
    let target_lease = LeaseRef::from_mount(&target_mount);
    assert!(
        h.snapshot(&target_window, &target_lease)
            .group
            .tabs
            .is_empty()
    );
    assert!(h.tab("main", &main_lease, &t2).is_some());
    // Explicit ready before measurement still waits for layout.
    let ready = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferReady {
            transfer_id: transfer_id.clone(),
        },
    );
    assert!(ready.accepted);
    assert_eq!(ready.result.unwrap()["committed"], false);
    assert!(h.tab("main", &main_lease, &t2).is_some());

    // Target measures: commit. Both windows get snapshots; no broadcast.
    h.events();
    let measured = h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1));
    assert!(measured.accepted);
    let main_snapshot = h.snapshot("main", &main_lease);
    let main_ids: Vec<&str> = main_snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(main_ids.len(), 3); // blank + t1 + t3
    assert!(main_ids.contains(&t1.as_str()));
    assert!(main_ids.contains(&t3.as_str()));
    assert!(!main_ids.contains(&t2.as_str()));
    // Source active tab (t3) was not moved, so the main selection is unchanged.
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t3.as_str())
    );
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(target_snapshot.group.tabs.len(), 1);
    assert_eq!(target_snapshot.group.tabs[0].id, t2);
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    assert_eq!(target_snapshot.group.tabs[0].phase, TabPhase::Ready);
    assert_eq!(
        target_snapshot.group.tabs[0].committed_url.as_deref(),
        Some("https://example.org/two")
    );
    let events = h.events();
    assert!(events.iter().any(|event| event.name == "browser://change"
        && event.target == "main"
        && event.payload["kind"] == "snapshot"));
    assert!(events.iter().any(|event| event.name == "browser://change"
        && event.target == target_window
        && event.payload["kind"] == "snapshot"));
    assert!(
        events
            .iter()
            .all(|event| event.target == "main" || event.target == target_window)
    );

    // Ownership is exclusive: the source window cannot touch the moved tab; the
    // target window can.
    let error = h.apply_err(
        "main",
        &main_lease,
        BrowserAction::Close { tab_id: t2.clone() },
    );
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("owner"));
    let closed = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::Close { tab_id: t2.clone() },
    );
    assert!(closed.accepted);
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(target_snapshot.group.tabs.len(), 1);
    assert_eq!(target_snapshot.group.tabs[0].phase, TabPhase::Blank);
}

#[test]
fn transfer_abort_rolls_back_target_and_unlocks_tabs() {
    let h = Harness::new();
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let _t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    h.events();
    let aborted = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferAbort {
            transfer_id: transfer_id.clone(),
        },
    );
    assert_eq!(aborted.result.unwrap()["aborted"], true);
    // Source tabs remain and are unlocked; the target group is gone.
    assert!(h.tab("main", &main_lease, &t2).is_some());
    {
        let inner = h.service.lock();
        assert!(inner.session.transfers.is_empty());
        assert!(
            inner
                .session
                .groups
                .iter()
                .all(|group| group.window_label != target_window)
        );
    }
    let selected = h.apply(
        "main",
        &main_lease,
        BrowserAction::Select { tab_id: t2.clone() },
    );
    assert!(selected.accepted);
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("abort notice");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "CANCELLED");
    assert_eq!(notice.payload["delta"]["detailId"], "transfer-aborted");
    // Repeated abort is idempotent.
    let again = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferAbort { transfer_id },
    );
    assert_eq!(again.result.unwrap()["already"], true);
}

#[test]
fn transfer_timeout_rolls_back_and_notifies_source() {
    let h = Harness::new();
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let _t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    h.events();
    // Advance past the 10 s preparation deadline.
    h.service.expire_transfers_at(now_ms() + 20_000);
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("timeout notice");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "TIMEOUT");
    assert_eq!(notice.payload["delta"]["detailId"], "transfer-timeout");
    assert_eq!(notice.payload["delta"]["action"], "retry");
    assert!(h.tab("main", &main_lease, &t2).is_some());
    assert!(
        h.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
    assert!(h.service.lock().session.transfers.is_empty());
    assert!(
        h.apply(
            "main",
            &main_lease,
            BrowserAction::Select { tab_id: t2.clone() }
        )
        .accepted
    );
}

#[test]
fn merge_back_to_main_waits_for_main_measurement_then_closes_source_window() {
    let fixture = detached_fixture();
    let mut h = fixture.h;
    let main_lease = fixture.main_lease;
    let target_window = fixture.target_window;
    let target_lease = fixture.target_lease;
    let t2 = fixture.t2;
    let _ = (fixture.t1, fixture.t3);
    // Main window has never measured (it is not showing the browser surface).
    assert!(h.tab("main", &main_lease, &t2).is_none());
    h.events();
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "main".into(),
            docs: vec![],
        },
    );
    assert!(prepared.accepted);
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    assert_eq!(value["targetWindow"], "main");
    // Not committed yet: main has to reveal the browser and measure first.
    assert!(h.tab(&target_window, &target_lease, &t2).is_some());
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://open-request"
                && event.target == "main"
                && event.payload["mode"] == "open"
                && event.payload["operationId"] == transfer_id.as_str())
    );

    // Main shell switches to browser mode and reports its page rectangle.
    h.events();
    let measured = h.apply("main", &main_lease, layout(1000.0, 650.0, 1));
    assert!(measured.accepted);
    let main_snapshot = h.snapshot("main", &main_lease);
    let ids: Vec<&str> = main_snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(ids.len(), 4); // blank + t1 + t3 preserved, moved t2 appended
    assert_eq!(ids[3], t2.as_str());
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    assert_eq!(main_snapshot.group.tabs[3].phase, TabPhase::Ready);
    let events = super::handoff::settle_source(&h, &target_window);
    assert!(events.iter().any(|event| event.name == "browser://change"
        && event.target == "main"
        && event.payload["kind"] == "snapshot"));
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );
    // The detached window's lease is stale after its group closed.
    let error = h
        .service
        .browser_snapshot(&target_window, &target_lease.lease_id, target_lease.epoch)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert!(h.service.lock().session.transfers.is_empty());
}

#[test]
fn system_close_merges_back_when_main_already_visible() {
    let fixture = detached_fixture();
    let mut h = fixture.h;
    let main_lease = fixture.main_lease;
    let target_window = fixture.target_window;
    let t2 = fixture.t2;
    let _ = (fixture.t1, fixture.t3);
    // Put the main window into browser mode with a visible measured layout.
    let main_layout = h.apply("main", &main_lease, layout(1000.0, 650.0, 1));
    assert!(main_layout.accepted);
    h.events();
    // System close request on the detached window starts the merge-back; main
    // is already mounted and measured so it commits immediately.
    {
        let mut inner = h.service.lock();
        let closing = h
            .service
            .start_merge_to_main_inner(&mut inner, None, &target_window);
        assert!(!closing);
    }
    h.service.flush();
    let main_snapshot = h.snapshot("main", &main_lease);
    let ids: Vec<&str> = main_snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(ids.contains(&t2.as_str()));
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );
    assert!(
        h.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
}

#[test]
fn unexpected_window_destroy_recovers_tabs_as_pending_card() {
    let fixture = detached_fixture();
    let mut h = fixture.h;
    let main_lease = fixture.main_lease;
    let target_window = fixture.target_window;
    let t2 = fixture.t2;
    let _ = (fixture.t1, fixture.t3);
    assert!(h.tab("main", &main_lease, &t2).is_none());
    h.events();
    {
        let mut inner = h.service.lock();
        h.service
            .handle_window_destroyed(&mut inner, None, &target_window);
    }
    h.service.flush();
    // The restorable page becomes a pending restore card, not a silent replay.
    let snapshot = h.snapshot("main", &main_lease);
    let pending = snapshot.pending_restore.expect("recovery card");
    assert_eq!(pending.total_restorable, 1);
    assert_eq!(pending.entries[0].id, t2);
    assert_eq!(
        pending.entries[0].url.as_deref(),
        Some("https://example.org/two")
    );
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://open-request" && event.target == "main")
    );
    assert!(events.iter().any(|event| event.name == "browser://change"
        && event.target == "main"
        && event.payload["kind"] == "snapshot"));
    assert!(
        h.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
    // Restoring consumes the recovery card and merges the tab into main.
    let restored = h.apply(
        "main",
        &main_lease,
        BrowserAction::SessionRestore { generation: None },
    );
    assert_eq!(restored.result.unwrap()["restored"], 1);
    assert!(h.tab("main", &main_lease, &t2).is_some());
    assert!(h.snapshot("main", &main_lease).pending_restore.is_none());
}

#[test]
fn target_window_destroyed_during_prepare_rolls_back() {
    let h = Harness::new();
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let _t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    h.events();
    {
        let mut inner = h.service.lock();
        h.service
            .handle_window_destroyed(&mut inner, None, &target_window);
    }
    h.service.flush();
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("rollback notice");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "CANCELLED");
    assert_eq!(
        notice.payload["delta"]["detailId"],
        "transfer-target-closed"
    );
    assert!(h.tab("main", &main_lease, &t2).is_some());
    assert!(h.service.lock().session.transfers.is_empty());
    assert!(
        h.apply(
            "main",
            &main_lease,
            BrowserAction::Select { tab_id: t2.clone() }
        )
        .accepted
    );
}

#[test]
fn source_window_destroyed_during_prepare_recovers_tabs_and_aborts_target() {
    let h = Harness::new();
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t2.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    {
        let mut inner = h.service.lock();
        h.service.handle_window_destroyed(&mut inner, None, "main");
    }
    h.service.flush();
    let inner = h.service.lock();
    // Target transfer is rolled back and target group closed.
    assert!(inner.session.transfers.is_empty());
    assert!(
        inner
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
    // Source tabs become a saved recovery pending set (main window is gone).
    let pending = inner.pending.as_ref().expect("saved recovery pending");
    let ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert!(ids.contains(&t1.as_str()));
    assert!(ids.contains(&t2.as_str()));
    assert!(inner.session.groups.is_empty());
}
