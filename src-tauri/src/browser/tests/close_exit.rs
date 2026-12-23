//! S03 app-exit batch and window-close timeout tests (review round 2; split
//! from close_window.rs).

use super::guard_support::*;
use super::harness::{Harness, LeaseRef};
use crate::browser::close_guard::{ensure_window_close_hold, window_close_pending, with_guards};
use crate::browser::model::*;
use crate::browser::view_transport::{MockTransport, install_test_transport};
use std::sync::Arc;

// ── S03 app-exit batch and timeout semantics (review round 2) ─────────────

fn main_with_detached_edits(
    h: &Harness,
    mock: &Arc<MockTransport>,
) -> (
    LeaseRef,
    LeaseRef,
    String,
    LocalFixture,
    LocalFixture,
    String,
) {
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let main_local = open_local(h, &main_lease, "main-edit.html", "<p>main</p>");
    let det_local = open_local(h, &main_lease, "det-edit.html", "<p>det</p>");
    let det_web = h.open_url(&main_lease, "https://example.org/det", "Det");
    h.service
        .lock()
        .session
        .tab_mut(&det_web)
        .unwrap()
        .view_ready = true;
    mock.hold(&[det_web.as_str()]);
    let prepared = prepare_main_transfer(
        h,
        &main_lease,
        vec![det_local.id.clone(), det_web.clone()],
        "detached",
        vec![doc(&det_local.id, &det_local.path, 0, false, false)],
    );
    assert!(prepared.accepted, "prepare transfer: {prepared:?}");
    let value = prepared.result.unwrap();
    let (target_window, target_lease) = mount_and_measure(h, &value, "mount-det-exit");
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    (
        main_lease,
        target_lease,
        target_window,
        main_local,
        det_local,
        det_web,
    )
}

fn detached_child_approve(
    h: &Harness,
    window: &str,
    lease: &LeaseRef,
    local: &LocalFixture,
    web: &str,
    edit_version: u64,
) {
    let child = h.apply(
        window,
        lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: vec![doc(&local.id, &local.path, edit_version, true, false)],
        },
    );
    assert!(child.accepted, "child prepare: {child:?}");
    let value = child.result.unwrap();
    assert_eq!(value["exitBatch"], true);
    let child_op = value["operationId"].as_str().unwrap().to_string();
    let blocked = h.apply(
        window,
        lease,
        BrowserAction::CloseCommit {
            operation_id: child_op.clone(),
            decisions: vec![decision(&local.id, edit_version, "discarded")],
            confirmed_leave: vec![],
        },
    );
    if blocked
        .result
        .as_ref()
        .is_some_and(|value| value["blocked"] == true)
    {
        let confirmed = h.apply(
            window,
            lease,
            BrowserAction::CloseCommit {
                operation_id: child_op,
                decisions: vec![decision(&local.id, edit_version, "discarded")],
                confirmed_leave: vec![web.to_string()],
            },
        );
        let result = confirmed.result.unwrap();
        assert_eq!(result["mode"], "confirmed");
        assert_eq!(result["exitBatch"], true);
    } else {
        let result = blocked.result.unwrap();
        assert_eq!(result["mode"], "confirmed");
        assert_eq!(result["exitBatch"], true);
    }
}

#[test]
fn exit_batch_covers_main_and_detached_windows_and_requires_every_approval() {
    let h = Harness::new();
    let mock = MockTransport::new(true);
    install_test_transport(&h.service, mock.clone());
    let (main_lease, target_lease, target_window, main_local, det_local, det_web) =
        main_with_detached_edits(&h, &mock);
    mock.block_leave(&det_web, "example.org");
    h.events();

    let prepared = h
        .service
        .exit_prepare(&[doc(&main_local.id, &main_local.path, 5, true, false)])
        .unwrap();
    let value = prepared.result.clone().unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    assert_eq!(value["exitBatch"], true);
    assert_eq!(value["leaveState"], "allowed");
    let windows = value["exitWindows"].as_array().unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0]["window"], "main");
    assert_eq!(windows[0]["status"], "pending");
    let detached_entry = windows
        .iter()
        .find(|entry| entry["window"] == target_window.as_str())
        .expect("detached window in exit batch");
    assert_eq!(detached_entry["status"], "pending");
    let events = h.events();
    assert!(
        events.iter().any(|event| {
            event.name == "browser://exit-request" && event.target == target_window
        })
    );

    // Main commits before the detached window resolves: pending, zero mutation.
    let pending = h
        .service
        .exit_commit(&op, &[decision(&main_local.id, 5, "discarded")], &[])
        .unwrap();
    let pending_value = pending.result.unwrap();
    assert_eq!(pending_value["mode"], "exit-pending");
    assert_eq!(pending_value["exitPending"][0], target_window.as_str());
    assert!(h.tab("main", &main_lease, &main_local.id).is_some());

    // Detached preflight is destructive for exit (probes its loaded page) even
    // though normal detached-window close is a lossless live move.
    let child = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: vec![doc(&det_local.id, &det_local.path, 4, true, false)],
        },
    );
    assert!(child.accepted, "child prepare: {child:?}");
    let child_value = child.result.unwrap();
    assert_eq!(child_value["exitBatch"], true);
    assert_eq!(child_value["leaveState"], "needs-confirm");
    assert_eq!(child_value["leave"][0]["tabId"], det_web.as_str());
    let child_op = child_value["operationId"].as_str().unwrap().to_string();
    let blocked = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: child_op.clone(),
            decisions: vec![decision(&det_local.id, 4, "discarded")],
            confirmed_leave: vec![],
        },
    );
    let blocked_value = blocked.result.unwrap();
    assert_eq!(blocked_value["blocked"], true);
    assert_eq!(blocked_value["mode"], "leave-required");
    assert_eq!(blocked_value["leaveState"], "needs-confirm");
    assert_eq!(blocked_value["exitBatch"], true);
    h.events();
    let confirmed = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: child_op,
            decisions: vec![decision(&det_local.id, 4, "discarded")],
            confirmed_leave: vec![det_web.clone()],
        },
    );
    let confirmed_value = confirmed.result.unwrap();
    assert_eq!(confirmed_value["mode"], "confirmed");
    assert_eq!(confirmed_value["exitBatch"], true);
    // Approval keeps the detached window and its tabs open.
    assert!(
        h.tab(&target_window, &target_lease, &det_local.id)
            .is_some()
    );
    assert!(h.tab(&target_window, &target_lease, &det_web).is_some());
    let events = h.events();
    assert!(events.iter().any(|event| {
        event.name == "browser://exit-status"
            && event.target == "main"
            && event.payload["status"] == "approved"
            && event.payload["sourceWindow"] == target_window.as_str()
    }));

    // Main commit succeeds once every window approved; nothing is merged/closed.
    let committed = h
        .service
        .exit_commit(&op, &[decision(&main_local.id, 5, "discarded")], &[])
        .unwrap();
    assert_eq!(committed.result.unwrap()["mode"], "confirmed");
    assert!(h.tab("main", &main_lease, &main_local.id).is_some());
    assert!(
        h.tab(&target_window, &target_lease, &det_local.id)
            .is_some()
    );
    assert_eq!(h.service.lock().session.transfers.len(), 0);
    assert_eq!(active_local_sessions(&h), 1);
    // Guards released: a fresh exit preflight works immediately.
    let retry = h.service.exit_prepare(&[]).unwrap();
    let retry_op = retry.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    h.service.exit_cancel(&retry_op).unwrap();
}

#[test]
fn exit_batch_aborts_on_detached_cancel_and_preserves_edits() {
    let h = Harness::new();
    let mock = MockTransport::new(true);
    install_test_transport(&h.service, mock.clone());
    let (main_lease, target_lease, target_window, main_local, det_local, det_web) =
        main_with_detached_edits(&h, &mock);
    let prepared = h
        .service
        .exit_prepare(&[doc(&main_local.id, &main_local.path, 5, true, false)])
        .unwrap();
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let child = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: vec![doc(&det_local.id, &det_local.path, 4, true, false)],
        },
    );
    let child_value = child.result.unwrap();
    let child_op = child_value["operationId"].as_str().unwrap().to_string();
    let cancelled = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: child_op,
            decisions: vec![decision(&det_local.id, 4, "cancelled")],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(cancelled.result.unwrap()["cancelled"], true);
    let events = h.events();
    assert!(events.iter().any(|event| {
        event.name == "browser://exit-status"
            && event.target == "main"
            && event.payload["status"] == "cancelled"
            && event.payload["sourceWindow"] == target_window.as_str()
    }));
    // All guards are released: main commit is stale, both windows keep edits.
    let stale = h
        .service
        .exit_commit(&op, &[decision(&main_local.id, 5, "discarded")], &[]);
    assert!(stale.is_err());
    assert!(h.tab("main", &main_lease, &main_local.id).is_some());
    assert!(
        h.tab(&target_window, &target_lease, &det_local.id)
            .is_some()
    );
    assert!(h.tab(&target_window, &target_lease, &det_web).is_some());
    assert_eq!(active_local_sessions(&h), 1);
    // Retry works cleanly.
    let retry = h.service.exit_prepare(&[]).unwrap();
    let retry_op = retry.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    h.service.exit_cancel(&retry_op).unwrap();
}

#[test]
fn exit_covers_hidden_main_group_with_path_matched_docs_and_detached_edits() {
    let h = Harness::new();
    let mock = MockTransport::new(true);
    install_test_transport(&h.service, mock.clone());
    let (main_lease, target_lease, target_window, main_local, det_local, det_web) =
        main_with_detached_edits(&h, &mock);
    // Main switches to Explorer: lease and snapshot released, hidden group stays.
    h.service
        .browser_release(None, "main", &main_lease.lease_id, main_lease.epoch)
        .unwrap();
    assert_eq!(active_local_sessions(&h), 1);
    // The main renderer sends dirty docs without tab ids; Core matches by path.
    let docs = vec![LocalDocSnapshot {
        tab_id: String::new(),
        path: main_local.path.clone(),
        edit_version: 5,
        dirty: true,
        read_only: false,
        decision: None,
    }];
    let prepared = h.service.exit_prepare(&docs).unwrap();
    let value = prepared.result.unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    let dirty = value["dirty"].as_array().unwrap();
    assert_eq!(dirty.len(), 1);
    assert_eq!(dirty[0]["tabId"], main_local.id.as_str());
    assert_eq!(dirty[0]["editVersion"], 5);
    assert_eq!(value["exitWindows"].as_array().unwrap().len(), 2);

    // Detached window has its own dirty document + guarded page.
    detached_child_approve(&h, &target_window, &target_lease, &det_local, &det_web, 4);
    let committed = h
        .service
        .exit_commit(&op, &[decision(&main_local.id, 5, "discarded")], &[])
        .unwrap();
    assert_eq!(committed.result.unwrap()["mode"], "confirmed");
    assert_eq!(h.service.lock().session.transfers.len(), 0);
    // Hidden main group still owns its tab; detached owns its tabs.
    let inner = h.service.lock();
    let main_group = inner
        .session
        .groups
        .iter()
        .find(|group| group.window_label == "main")
        .expect("hidden main group kept");
    assert!(main_group.tabs.iter().any(|tab| tab.id == main_local.id));
    let detached_group = inner
        .session
        .groups
        .iter()
        .find(|group| group.window_label == target_window)
        .expect("detached group kept");
    assert!(detached_group.tabs.iter().any(|tab| tab.id == det_local.id));
    assert!(detached_group.tabs.iter().any(|tab| tab.id == det_web));
}

#[test]
fn detached_close_hold_timeout_keeps_local_edits_and_allows_retry() {
    let h = Harness::new();
    let mock = MockTransport::new(true);
    install_test_transport(&h.service, mock.clone());
    let (main_lease, target_lease, target_window, _main_local, det_local, det_web) =
        main_with_detached_edits(&h, &mock);
    h.events();
    let (hold, created) = ensure_window_close_hold(&h.service, &target_window);
    assert!(created);
    h.service
        .expire_window_close_hold_at(&target_window, hold.created_at);
    // A window that may hold unsaved local edits is kept open: no implicit
    // destructive consent, no merge transfer started.
    assert!(
        h.tab(&target_window, &target_lease, &det_local.id)
            .is_some()
    );
    assert!(h.tab(&target_window, &target_lease, &det_web).is_some());
    assert!(h.tab("main", &main_lease, &det_local.id).is_none());
    assert_eq!(h.service.lock().session.transfers.len(), 0);
    assert!(!window_close_pending(&h.service, &target_window));
    let events = h.events();
    assert!(events.iter().any(|event| {
        event.name == "browser://change"
            && event.target == target_window
            && serde_json::to_string(&event.payload)
                .unwrap_or_default()
                .contains("close-timeout-retry")
    }));

    // Retry: a fresh close request runs full preflight and merges on commit.
    let (_hold2, created2) = ensure_window_close_hold(&h.service, &target_window);
    assert!(created2);
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: vec![doc(&det_local.id, &det_local.path, 4, true, false)],
        },
    );
    assert!(prepared.accepted, "retry prepare: {prepared:?}");
    let value = prepared.result.unwrap();
    assert_eq!(value["leaveState"], "allowed");
    let op = value["operationId"].as_str().unwrap().to_string();
    let committed = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&det_local.id, 4, "saved")],
            confirmed_leave: vec![],
        },
    );
    let result = committed.result.unwrap();
    assert_eq!(result["mode"], "merge");
    assert!(h.tab("main", &main_lease, &det_local.id).is_some());
}

#[test]
fn timeout_auto_merge_is_marked_as_timeout_not_user_confirmation() {
    let h = Harness::new();
    let (_main_lease, t1, _target_lease, target_window) = detached_window_with_tab(&h);
    // Main has not measured yet, so the fallback merge stays pending and its
    // guard is observable.
    h.events();
    let (hold, created) = ensure_window_close_hold(&h.service, &target_window);
    assert!(created);
    h.service
        .expire_window_close_hold_at(&target_window, hold.created_at);
    let guard = with_guards(&h.service, |store| {
        store
            .transfer_guards
            .iter()
            .find(|guard| guard.source_window == target_window)
            .cloned()
    });
    let guard = guard.expect("timeout fallback should start a pending merge");
    assert!(
        guard.auto_timeout,
        "timeout fallback flagged separately from user confirmation"
    );
    assert_eq!(guard.confirmed_reload, true);
    assert_eq!(
        h.tab("main", &_main_lease, &t1).is_some()
            || h.tab(&target_window, &_target_lease, &t1).is_some(),
        true
    );
}
