//! R02 window-close tests: main-window exit preflight confirmation (no
//! mutation), detached-window close holds, 1500 ms fallback, leave protection,
//! dirty local tab protection across merge-back and local-document transfer
//! preflight guards.

use super::guard_support::*;
use super::harness::{Harness, LeaseRef};
use crate::browser::close_guard::{ensure_window_close_hold, window_close_pending};
use crate::browser::model::*;
use std::path::Path;

#[test]
fn main_window_exit_preflight_confirm_is_non_destructive_and_leave_retries_in_place() {
    let (h, lease, mock) = main_with_mock(true);
    let local = open_local(&h, &lease, "draft.html", "<p>draft</p>");
    let web = h.open_url(&lease, "https://example.org/edit", "Edit");
    mock.block_leave(&web, "example.org");
    let before = group_tab_ids(&h, &lease);
    let active_before = h.snapshot("main", &lease).group.active_tab_id;
    let revision_before = h.rev();
    let docs = vec![doc(&local.id, &local.path, 2, true, false)];

    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: docs.clone(),
        },
    );
    let value = prepared.result.unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    assert_eq!(value["target"], "window");
    assert_eq!(value["platformLeaveSupported"], true);
    assert_eq!(value["leave"][0]["tabId"], web.as_str());
    assert_eq!(value["dirty"][0]["tabId"], local.id.as_str());

    // Leave protection not yet confirmed: blocked result, guard alive, no state
    // change (even though all dirty decisions were supplied).
    let blocked = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![decision(&local.id, 2, "saved")],
            confirmed_leave: vec![],
        },
    );
    let blocked_value = blocked.result.unwrap();
    assert_eq!(blocked_value["blocked"], true);
    assert_eq!(blocked_value["mode"], "leave-required");
    assert_eq!(h.rev(), revision_before);
    assert_eq!(group_tab_ids(&h, &lease), before);
    assert_eq!(active_local_sessions(&h), 1);
    let still_busy = h.apply_err(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: docs.clone(),
        },
    );
    assert_eq!(still_busy.detail_id.as_deref(), Some("close-busy"));

    // Retry with the same operation id, decisions and confirmed leave.
    let confirmed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&local.id, 2, "saved")],
            confirmed_leave: vec![web.clone()],
        },
    );
    let result = confirmed.result.unwrap();
    assert_eq!(result["mode"], "confirmed");
    assert_eq!(result["blocked"], false);
    assert_eq!(result["cancelled"], false);
    assert_eq!(result["closedTabs"].as_array().unwrap().len(), 0);
    // Exit confirmation never closes tabs, clears local sessions or bumps the
    // session revision; Core exit still freezes the session separately.
    assert_eq!(h.rev(), revision_before);
    assert_eq!(group_tab_ids(&h, &lease), before);
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id,
        active_before
    );
    assert_eq!(active_local_sessions(&h), 1);
    assert_eq!(pop_recent_closed(&h), None);
    // Guard released: a fresh prepare succeeds, and cancel clears it.
    let again = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs,
        },
    );
    assert!(again.accepted);
    let op = again.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let cancelled = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCancel { operation_id: op },
    );
    assert_eq!(cancelled.result.unwrap()["cancelled"], true);
    assert_eq!(group_tab_ids(&h, &lease), before);
}

fn detached_window_with_tab(h: &Harness) -> (LeaseRef, String, LeaseRef, String) {
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    assert!(prepared.accepted, "prepare transfer: {prepared:?}");
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let target_mount = h.open_window(&target_window, "mount-det", Some(&transfer_id));
    let target_lease = LeaseRef::from_mount(&target_mount);
    assert!(
        h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1))
            .accepted
    );
    (main_lease, t1, target_lease, target_window)
}

#[test]
fn detached_close_hold_falls_back_only_when_preflight_never_starts() {
    // Fallback: a held close request with no close.prepare merges after expiry.
    let h = Harness::new();
    let (main_lease, t1, target_lease, target_window) = detached_window_with_tab(&h);
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    h.events();
    let (hold, created) = ensure_window_close_hold(&h.service, &target_window);
    assert!(created);
    assert!(window_close_pending(&h.service, &target_window));
    h.service
        .expire_window_close_hold_at(&target_window, hold.created_at);
    let main_snapshot = h.snapshot("main", &main_lease);
    let ids: Vec<&str> = main_snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(ids.contains(&t1.as_str()));
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t1.as_str())
    );
    assert!(
        h.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );

    // Prepared hold: close.prepare attaches; expiry must not merge; cancel keeps
    // both windows and tabs intact.
    let h = Harness::new();
    let (main_lease, t1, target_lease, target_window) = detached_window_with_tab(&h);
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    h.events();
    let (hold, created) = ensure_window_close_hold(&h.service, &target_window);
    assert!(created);
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: vec![],
        },
    );
    assert!(prepared.accepted, "window prepare: {prepared:?}");
    let value = prepared.result.unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    assert_eq!(value["target"], "window");
    assert_eq!(value["tabIds"].as_array().unwrap().len(), 1);
    h.service
        .expire_window_close_hold_at(&target_window, hold.created_at);
    // Expiry after prepare is a no-op: the window and its tab remain.
    assert!(h.tab(&target_window, &target_lease, &t1).is_some());
    assert!(h.tab("main", &main_lease, &t1).is_none());
    let cancelled = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCancel { operation_id: op },
    );
    assert_eq!(cancelled.result.unwrap()["cancelled"], true);
    assert!(!window_close_pending(&h.service, &target_window));
    assert!(h.tab(&target_window, &target_lease, &t1).is_some());

    // Explicit window close commit now merges back to main and closes the
    // detached window.
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: vec![],
        },
    );
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let committed = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![],
            confirmed_leave: vec![],
        },
    );
    assert!(committed.accepted, "window commit: {committed:?}");
    let result = committed.result.unwrap();
    assert_eq!(result["mode"], "merge");
    assert_eq!(result["merged"], true);
    assert_eq!(result["closing"], true);
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t1.as_str())
    );
    assert!(
        h.service
            .browser_snapshot(&target_window, &target_lease.lease_id, target_lease.epoch)
            .is_err()
    );
}

#[test]
fn detached_window_close_protects_dirty_local_tab_before_merge() {
    let (h, main_lease, mock) = main_with_mock(true);
    let local = open_local(&h, &main_lease, "draft.html", "<p>draft</p>");
    let local_path = local.path.clone();
    let web = h.open_url(&main_lease, "https://example.org/one", "One");
    // The web page has a native view. Moving the whole group is a lossless
    // live move, so a window-close merge does not require leave confirmation.
    h.service.lock().session.tab_mut(&web).unwrap().view_ready = true;
    mock.hold(&[web.as_str()]);
    mock.block_leave(&web, "example.org");
    let before = group_tab_ids(&h, &main_lease);
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: before.clone(),
            target: "detached".into(),
            docs: vec![doc(&local.id, &local_path, 0, false, false)],
        },
    );
    assert!(prepared.accepted, "transfer prepare: {prepared:?}");
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let target_mount = h.open_window(&target_window, "mount-det2", Some(&transfer_id));
    let target_lease = LeaseRef::from_mount(&target_mount);
    assert!(
        h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1))
            .accepted
    );
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    assert_eq!(active_local_sessions(&h), 0, "local session handed off");
    assert!(Path::new(&local_path).exists());
    let detached_local = h
        .tab(&target_window, &target_lease, &local.id)
        .expect("moved local tab");
    let detached_state = detached_local.local.unwrap();
    assert!(detached_state.needs_open);
    assert!(detached_state.preview.is_none());
    h.events();

    let docs = vec![doc(&local.id, &local_path, 4, true, false)];
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: docs.clone(),
        },
    );
    let value = prepared.result.unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    assert_eq!(value["platformLeaveSupported"], true);
    assert!(
        value["leave"].as_array().unwrap().is_empty(),
        "lossless live merge does not probe/destroy pages"
    );
    assert_eq!(value["dirty"][0]["tabId"], local.id.as_str());
    assert_eq!(value["dirty"][0]["canSave"], true);

    // User cancels the dirty document: nothing moves, the window stays open.
    let cancelled = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![decision(&local.id, 4, "cancelled")],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(cancelled.result.unwrap()["cancelled"], true);
    assert!(h.tab(&target_window, &target_lease, &local.id).is_some());
    assert!(h.tab(&target_window, &target_lease, &web).is_some());
    assert!(h.tab("main", &main_lease, &web).is_none());
    assert_eq!(h.service.lock().session.transfers.len(), 0);

    // New close request: save the local document; merge back to main.
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::ClosePrepare {
            kind: "window".into(),
            tab_id: None,
            docs: docs.clone(),
        },
    );
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let committed = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&local.id, 4, "saved")],
            confirmed_leave: vec![],
        },
    );
    assert!(committed.accepted, "window close commit: {committed:?}");
    let result = committed.result.unwrap();
    assert_eq!(result["mode"], "merge");
    assert_eq!(result["merged"], true);
    assert_eq!(result["closing"], true);
    let main_snapshot = h.snapshot("main", &main_lease);
    let moved_ids: Vec<&str> = main_snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(
        moved_ids,
        before.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(web.as_str())
    );
    let merged_local = h.tab("main", &main_lease, &local.id).unwrap();
    assert!(merged_local.local.unwrap().needs_open);
    // The local file was not deleted and its backing path survived handoff.
    assert!(Path::new(&local_path).exists());
    assert!(
        main_snapshot.pending_restore.is_none(),
        "merge is not a recovery card"
    );
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );
}

// ── R05 local-document guard preflight (transfer.prepare docs) ───────────

#[test]
fn transfer_prepare_requires_local_doc_decisions_and_rejects_readonly_save() {
    let (h, lease, _mock) = main_with_mock(true);
    let LocalFixture {
        id: temp_id,
        path: temp_path,
    } = {
        let temp = crate::viewer::create_temp("mail.html", b"<p>mail</p>").unwrap();
        let grant = h
            .service
            .local_grant(
                "main",
                &temp.path,
                "mail-attachment",
                Some("mail-attachment"),
                Some("temp-doc-grant"),
            )
            .unwrap();
        request_and_open_local(&h, &lease, &grant, "temp-doc-req")
    };
    // Missing docs are rejected with transfer-doc-missing before any target is
    // created.
    let missing = h.apply_err(
        "main",
        &lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![temp_id.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    assert_eq!(missing.code, ErrorCode::PolicyDenied);
    assert_eq!(missing.detail_id.as_deref(), Some("transfer-doc-missing"));

    let no_decision = h.apply_err(
        "main",
        &lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![temp_id.clone()],
            target: "detached".into(),
            docs: vec![doc(&temp_id, &temp_path, 1, true, true)],
        },
    );
    assert_eq!(no_decision.code, ErrorCode::PolicyDenied);
    assert_eq!(
        no_decision.detail_id.as_deref(),
        Some("transfer-doc-decision")
    );

    let read_only_save = h.apply_err(
        "main",
        &lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![temp_id.clone()],
            target: "detached".into(),
            docs: vec![LocalDocSnapshot {
                tab_id: temp_id.clone(),
                path: temp_path.clone(),
                edit_version: 1,
                dirty: true,
                read_only: true,
                decision: Some("saved".into()),
            }],
        },
    );
    assert_eq!(read_only_save.code, ErrorCode::PolicyDenied);
    assert_eq!(
        read_only_save.detail_id.as_deref(),
        Some("transfer-doc-readonly")
    );
    assert!(h.service.lock().session.transfers.is_empty());
    assert_eq!(active_local_sessions(&h), 1);
    // Discarding a dirty read-only copy is accepted; abort leaves source intact.
    let ok = prepare_main_transfer(
        &h,
        &lease,
        vec![temp_id.clone()],
        "detached",
        vec![LocalDocSnapshot {
            tab_id: temp_id.clone(),
            path: temp_path.clone(),
            edit_version: 1,
            dirty: true,
            read_only: true,
            decision: Some("discarded".into()),
        }],
    );
    assert!(ok.accepted, "discard prepare: {ok:?}");
    let transfer_id = ok.result.unwrap()["transferId"]
        .as_str()
        .unwrap()
        .to_string();
    let aborted = h.apply("main", &lease, BrowserAction::TransferAbort { transfer_id });
    assert_eq!(aborted.result.unwrap()["aborted"], true);
    assert!(h.tab("main", &lease, &temp_id).is_some());
    assert_eq!(active_local_sessions(&h), 1);
    crate::viewer::release_temp(&temp_path).unwrap();
}
