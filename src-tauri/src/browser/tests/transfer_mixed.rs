//! R05 mixed-tab transfer tests: loaded web + local HTML + blank + deferred
//! tabs, pure logical groups, single local temp move, non-active/active moves,
//! live-move failure rollback, missing expected views, reattach, and
//! exactly-one-owner / no-early-load invariants.

use super::guard_support::*;
use crate::browser::model::*;
use crate::browser::view_transport::TransportCall;
use std::path::Path;

#[test]
fn mixed_tabs_live_move_moves_only_actual_views_and_hands_off_all_logical_tabs() {
    let (h, main_lease, mock) = main_with_mock(true);
    let t0 = ids_of(&h, "main", &main_lease)[0].clone();
    let a = h.open_url(&main_lease, "https://example.org/a", "A");
    h.service.lock().session.tab_mut(&a).unwrap().view_ready = true;
    mock.hold(&[a.as_str()]);
    let local_b = open_local(&h, &main_lease, "b.html", "<p>b</p>");
    let b = local_b.id;
    let b_path = local_b.path;
    let c = create_blank(&h, &main_lease);
    let d = "tab-deferred-d".to_string();
    push_deferred(&h, "main", &d, "https://example.org/d");
    assert!(
        h.apply(
            "main",
            &main_lease,
            BrowserAction::Select { tab_id: a.clone() }
        )
        .accepted
    );
    assert_eq!(
        ids_of(&h, "main", &main_lease),
        vec![t0.clone(), a.clone(), b.clone(), c.clone(), d.clone()]
    );

    let prepared = prepare_main_transfer(
        &h,
        &main_lease,
        vec![a.clone(), b.clone(), c.clone(), d.clone()],
        "detached",
        clean_doc(&b, &b_path),
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let value = prepared.result.clone().unwrap();
    assert_eq!(value["requiresReloadConfirm"], false);
    assert_eq!(value["platformLeaveSupported"], true);
    assert_eq!(value["destructive"], false);
    assert!(value["reloadTabIds"].as_array().unwrap().is_empty());
    assert!(value["stayTabIds"].as_array().unwrap().is_empty());
    assert_eq!(
        active_local_sessions(&h),
        1,
        "prepare must not revoke grants"
    );
    assert_eq!(ids_of(&h, "main", &main_lease).len(), 5);
    assert!(pending_transfer_guards(&h) == 1);

    // Clear the harness load records from tab creation so commit-time loads
    // (if any) are isolated.
    h.service.lock().session.load_schedule.test_loads.clear();
    let (target_window, target_lease) = mount_and_measure(&h, &value, "mount-mixed");
    let calls = mock.calls();
    let moves: Vec<&TransportCall> = calls
        .iter()
        .filter(|call| matches!(call, TransportCall::MoveViews { .. }))
        .collect();
    assert_eq!(moves.len(), 1, "exactly one move_views call: {calls:?}");
    match moves[0] {
        TransportCall::MoveViews {
            tab_ids,
            target,
            visible,
        } => {
            assert_eq!(tab_ids, &vec![a.clone()], "only loaded A has a native view");
            assert_eq!(target, &target_window);
            assert_eq!(*visible, true);
        }
        _ => unreachable!(),
    }
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(_)))
    );
    assert!(calls.iter().any(|call| matches!(
        call,
        TransportCall::ShowTab { window, tab_id } if window == &target_window && tab_id == &a
    )));

    // Ownership is exclusive for every logical tab.
    assert_single_owner(&h, &t0, "main");
    for id in [&a, &b, &c, &d] {
        assert_single_owner(&h, id.as_str(), &target_window);
    }
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t0.as_str())
    );
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(
        target_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![a.as_str(), b.as_str(), c.as_str(), d.as_str()]
    );
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(a.as_str())
    );
    let by_id = |id: &str| {
        target_snapshot
            .group
            .tabs
            .iter()
            .find(|tab| tab.id == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by_id(&a).phase, TabPhase::Ready);
    assert_eq!(
        by_id(&a).committed_url.as_deref(),
        Some("https://example.org/a")
    );
    let local_b = by_id(&b).local.expect("local B handed off");
    assert!(local_b.needs_open);
    assert!(local_b.preview.is_none());
    assert_eq!(local_b.document_generation, 0);
    assert!(!local_b.allow_network);
    assert!(local_b.proxy_mode.is_none());
    assert_eq!(local_b.path, b_path);
    assert_eq!(local_b.source, "local");
    assert_eq!(by_id(&b).phase, TabPhase::Deferred);
    assert_eq!(by_id(&c).phase, TabPhase::Blank);
    let deferred_d = by_id(&d);
    assert_eq!(deferred_d.phase, TabPhase::Deferred);
    assert_eq!(
        deferred_d.pending_url.as_deref(),
        Some("https://example.org/d")
    );
    assert_eq!(deferred_d.nav_id, 1);
    let inner = h.service.lock();
    assert!(
        !inner.session.tab(&d).unwrap().view_ready,
        "D must not load early"
    );
    assert!(!inner.session.tab(&c).unwrap().view_ready);
    assert!(inner.session.tab(&a).unwrap().view_ready);
    assert!(
        inner.session.load_schedule.test_loads.is_empty(),
        "no pending/deferred tab may be loaded by commit: {:?}",
        inner.session.load_schedule.test_loads
    );
    assert!(inner.session.transfers.is_empty());
    drop(inner);
    assert_eq!(
        active_local_sessions(&h),
        0,
        "old local grant revoked after commit"
    );
    assert_eq!(pending_transfer_guards(&h), 0);
    h.events();

    // Reattach: main measures first so the prepared transfer commits at once.
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    mock.clear_calls();
    let reattached = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![a.clone(), b.clone(), c.clone(), d.clone()],
            target: "main".into(),
            docs: clean_doc(&b, &b_path),
        },
    );
    assert!(reattached.accepted, "reattach prepare: {reattached:?}");
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![a.as_str(), b.as_str(), c.as_str(), d.as_str()],
        "reattach replaces main's unused auto placeholder instead of appending after it"
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(a.as_str())
    );
    assert!(
        h.tab("main", &main_lease, &t0).is_none(),
        "auto placeholder t0 was consumed by the merge"
    );
    for id in [&a, &b, &c, &d] {
        assert_single_owner(&h, id.as_str(), "main");
    }
    let reattached_b = main_snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == b)
        .unwrap()
        .local
        .clone()
        .unwrap();
    assert!(reattached_b.needs_open);
    assert!(reattached_b.preview.is_none());
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .find(|tab| tab.id == d)
            .unwrap()
            .phase,
        TabPhase::Deferred
    );
    let calls = mock.calls();
    let moves: Vec<&TransportCall> = calls
        .iter()
        .filter(|call| matches!(call, TransportCall::MoveViews { .. }))
        .collect();
    assert_eq!(moves.len(), 1);
    match moves[0] {
        TransportCall::MoveViews {
            tab_ids, target, ..
        } => {
            assert_eq!(tab_ids, &vec![a.clone()]);
            assert_eq!(target, "main");
        }
        _ => unreachable!(),
    }
    let events = super::handoff::settle_source(&h, &target_window);
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );
    let inner = h.service.lock();
    assert!(inner.session.load_schedule.test_loads.is_empty());
    assert!(
        inner
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
}

#[test]
fn pure_blank_and_local_group_moves_without_native_view_move() {
    let (h, main_lease, mock) = main_with_mock(true);
    let t0 = ids_of(&h, "main", &main_lease)[0].clone();
    let local_b = open_local(&h, &main_lease, "b.html", "<p>b</p>");
    let b = local_b.id;
    let b_path = local_b.path;
    let c = create_blank(&h, &main_lease);
    // Local open made B active; creating blank C in the background kept it.
    assert_eq!(
        h.snapshot("main", &main_lease)
            .group
            .active_tab_id
            .as_deref(),
        Some(b.as_str())
    );
    let prepared = prepare_main_transfer(
        &h,
        &main_lease,
        vec![t0.clone(), b.clone(), c.clone()],
        "detached",
        clean_doc(&b, &b_path),
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let value = prepared.result.clone().unwrap();
    assert_eq!(value["requiresReloadConfirm"], false);
    let (target_window, target_lease) = mount_and_measure(&h, &value, "mount-blank");
    let calls = mock.calls();
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::MoveViews { .. })),
        "empty native-view subset must not call move_views: {calls:?}"
    );
    assert!(calls.iter().any(|call| matches!(
        call,
        TransportCall::SetLayout { window, visible } if window == &target_window && *visible
    )));
    assert!(calls.iter().any(|call| matches!(
        call,
        TransportCall::HideWindow(window) if window == &target_window
    )));
    for id in [&t0, &b, &c] {
        assert_single_owner(&h, id.as_str(), &target_window);
    }
    let main_snapshot = h.snapshot("main", &main_lease);
    assert!(main_snapshot.group.tabs.is_empty());
    assert!(main_snapshot.group.active_tab_id.is_none());
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(
        target_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str(), b.as_str(), c.as_str()]
    );
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(b.as_str())
    );
    let moved_b = target_snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == b)
        .unwrap()
        .local
        .clone()
        .unwrap();
    assert!(moved_b.needs_open);
    assert!(moved_b.preview.is_none());
    assert_eq!(active_local_sessions(&h), 0);

    // Reattach the pure logical group back to main.
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    mock.clear_calls();
    let reattached = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t0.clone(), b.clone(), c.clone()],
            target: "main".into(),
            docs: clean_doc(&b, &b_path),
        },
    );
    assert!(reattached.accepted, "reattach: {reattached:?}");
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str(), b.as_str(), c.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(b.as_str())
    );
    for id in [&t0, &b, &c] {
        assert_single_owner(&h, id.as_str(), "main");
    }
    let calls = mock.calls();
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::MoveViews { .. }))
    );
    assert!(calls.iter().any(|call| matches!(
        call,
        TransportCall::HideWindow(window) if window == "main"
    )));
    assert_eq!(pending_transfer_guards(&h), 0);
}

#[test]
fn single_temp_local_move_keeps_temp_ownership_and_regrants_in_target() {
    let (h, main_lease, mock) = main_with_mock(true);
    let t0 = ids_of(&h, "main", &main_lease)[0].clone();
    let (local_b, old_token, temp_path) =
        open_temp_local(&h, &main_lease, "mail.html", "<h1>attachment</h1>");
    let b = local_b.id;
    let b_path = local_b.path;
    assert!(Path::new(&temp_path).exists());
    assert!(crate::viewer::is_owned_temp(Path::new(&temp_path)));
    assert_eq!(active_local_sessions(&h), 1);

    let prepared = prepare_main_transfer(
        &h,
        &main_lease,
        vec![b.clone()],
        "detached",
        vec![doc(&b, &b_path, 0, false, true)],
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let value = prepared.result.clone().unwrap();
    assert_eq!(value["requiresReloadConfirm"], false);
    assert!(value["destructive"] == false);
    let (target_window, target_lease) = mount_and_measure(&h, &value, "mount-temp");

    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t0.as_str())
    );
    assert_single_owner(&h, &t0, "main");
    assert_single_owner(&h, &b, &target_window);
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(target_snapshot.group.tabs.len(), 1);
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(b.as_str())
    );
    let moved = target_snapshot.group.tabs[0].clone();
    let local = moved.local.expect("local state");
    assert_eq!(moved.phase, TabPhase::Deferred);
    assert!(local.needs_open);
    assert!(local.preview.is_none());
    assert_eq!(local.source, "mail-attachment");
    assert_eq!(local.read_only_reason.as_deref(), Some("mail-attachment"));
    assert_eq!(local.path, b_path);
    assert_eq!(local.document_generation, 0);
    // Core revoked the old local session after commit, but did not delete the
    // owned temp copy needed by the target's re-grant.
    assert_eq!(active_local_sessions(&h), 0);
    assert!(Path::new(&temp_path).exists());
    assert!(crate::viewer::is_owned_temp(Path::new(&temp_path)));
    assert!(
        !mock
            .calls()
            .iter()
            .any(|call| matches!(call, TransportCall::MoveViews { .. }))
    );

    // The target window can re-grant the same owned temp file and open it; the
    // old preview token is not copied.
    let grant = h
        .service
        .local_grant(
            &target_window,
            &b_path,
            "mail-attachment",
            Some("mail-attachment"),
            Some("regrant-temp"),
        )
        .unwrap();
    let reopened = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(b.clone()),
            grant_id: grant.grant_id.clone(),
            request_id: None,
        }),
    );
    assert!(reopened.accepted, "regrant open in target: {reopened:?}");
    let reopened = h.tab(&target_window, &target_lease, &b).unwrap();
    let new_local = reopened.local.unwrap();
    assert!(!new_local.needs_open);
    let new_token = new_local.preview.expect("fresh preview").token;
    assert_ne!(new_token, old_token);
    assert_eq!(active_local_sessions(&h), 1);
    assert!(Path::new(&temp_path).exists());
    // Temp directory is removed only once the caller/owner releases it.
    crate::viewer::release_temp(&temp_path).unwrap();
    assert!(!Path::new(&temp_path).exists());
}

#[test]
fn live_move_failure_rolls_back_source_views_docs_and_retry_succeeds() {
    let (h, main_lease, mock) = main_with_mock(true);
    let t0 = ids_of(&h, "main", &main_lease)[0].clone();
    let a = h.open_url(&main_lease, "https://example.org/a", "A");
    h.service.lock().session.tab_mut(&a).unwrap().view_ready = true;
    mock.hold(&[a.as_str()]);
    let local_b = open_local(&h, &main_lease, "b.html", "<p>b</p>");
    let b = local_b.id;
    let b_path = local_b.path;
    let c = create_blank(&h, &main_lease);
    assert!(
        h.apply(
            "main",
            &main_lease,
            BrowserAction::Select { tab_id: a.clone() }
        )
        .accepted
    );
    let before = ids_of(&h, "main", &main_lease);
    assert_eq!(before, vec![t0.clone(), a.clone(), b.clone(), c.clone()]);
    mock.fail_next_move("driver-fail");
    h.events();

    let prepared = prepare_main_transfer(
        &h,
        &main_lease,
        vec![a.clone(), b.clone(), c.clone()],
        "detached",
        clean_doc(&b, &b_path),
    );
    assert!(prepared.accepted);
    let value = prepared.result.clone().unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let _ = mount_and_measure(&h, &value, "mount-fail");

    // Failure: source is untouched, local preview/temp references remain, the
    // target window created for this transfer is closed, and a retry notice is
    // delivered to the source.
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        before.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(a.as_str())
    );
    assert!(h.tab("main", &main_lease, &a).unwrap().phase == TabPhase::Ready);
    let kept_b = h.tab("main", &main_lease, &b).unwrap();
    assert!(!kept_b.local.as_ref().unwrap().needs_open);
    assert!(kept_b.local.as_ref().unwrap().preview.is_some());
    assert_eq!(active_local_sessions(&h), 1);
    assert!(pending_transfer_guards(&h) == 0);
    assert!(h.service.lock().session.transfers.is_empty());
    assert!(
        h.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.target == "main" && event.payload["kind"] == "notice")
        .expect("rollback notice");
    assert_eq!(notice.payload["delta"]["code"], "UNAVAILABLE");
    assert_eq!(notice.payload["delta"]["detailId"], "transfer-failed");
    assert_eq!(notice.payload["delta"]["action"], "retry");
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == target_window)
    );
    assert!(mock
        .calls()
        .iter()
        .any(|call| matches!(call, TransportCall::MoveViews { tab_ids, .. } if tab_ids == &vec![a.clone()])));

    // Retry succeeds without losing the local document or loaded page.
    mock.clear_calls();
    let retry = prepare_main_transfer(
        &h,
        &main_lease,
        vec![a.clone(), b.clone(), c.clone()],
        "detached",
        clean_doc(&b, &b_path),
    );
    assert!(retry.accepted, "retry prepare: {retry:?}");
    let value = retry.result.clone().unwrap();
    let (target_window, target_lease) = mount_and_measure(&h, &value, "mount-retry");
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t0.as_str())
    );
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(
        target_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![a.as_str(), b.as_str(), c.as_str()]
    );
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(a.as_str())
    );
    for id in [&a, &b, &c] {
        assert_single_owner(&h, id.as_str(), &target_window);
    }
    assert_eq!(active_local_sessions(&h), 0);
}

#[test]
fn missing_expected_view_fails_and_rolls_back_before_any_native_move() {
    // Case 1: Core expects a view (view_ready) but the driver reports none.
    let (h, main_lease, mock) = main_with_mock(true);
    let a = h.open_url(&main_lease, "https://example.org/a", "A");
    h.service.lock().session.tab_mut(&a).unwrap().view_ready = true;
    // Deliberately do not hold A in the fake driver.
    let prepared = prepare_main_transfer(&h, &main_lease, vec![a.clone()], "detached", vec![]);
    assert!(prepared.accepted);
    let value = prepared.result.clone().unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let _ = mount_and_measure(&h, &value, "mount-missing");
    let calls = mock.calls();
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::MoveViews { .. })),
        "missing expected view must fail before move_views: {calls:?}"
    );
    assert!(h.tab("main", &main_lease, &a).is_some());
    assert_eq!(active_local_sessions(&h), 0);
    assert!(
        h.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.target == "main" && event.payload["kind"] == "notice")
        .expect("missing view notice");
    assert_eq!(notice.payload["delta"]["detailId"], "transfer-missing-view");

    // Case 2: the driver cannot enumerate views; Core passes the expected
    // subset to move_views and the driver rejects it atomically.
    let (h2, lease2, mock2) = main_with_mock(true);
    let a2 = h2.open_url(&lease2, "https://example.org/a2", "A2");
    h2.service.lock().session.tab_mut(&a2).unwrap().view_ready = true;
    *mock2.report_held.lock().unwrap() = false;
    mock2.held.lock().unwrap().clear();
    let prepared = prepare_main_transfer(&h2, &lease2, vec![a2.clone()], "detached", vec![]);
    assert!(prepared.accepted);
    let value = prepared.result.clone().unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let _ = mount_and_measure(&h2, &value, "mount-reject");
    assert!(h2.tab("main", &lease2, &a2).is_some());
    let events = h2.events();
    let notice = events
        .iter()
        .find(|event| event.target == "main" && event.payload["kind"] == "notice")
        .expect("move failure notice");
    assert_eq!(notice.payload["delta"]["code"], "UNAVAILABLE");
    assert_eq!(notice.payload["delta"]["detailId"], "transfer-failed");
    assert!(mock2
        .calls()
        .iter()
        .any(|call| matches!(call, TransportCall::MoveViews { tab_ids, .. } if tab_ids == &vec![a2.clone()])));
    assert!(
        h2.service
            .lock()
            .session
            .groups
            .iter()
            .all(|group| group.window_label != target_window)
    );
}

#[test]
fn non_active_and_active_tab_moves_apply_successor_rules() {
    let (h, main_lease, mock) = main_with_mock(true);
    let t0 = ids_of(&h, "main", &main_lease)[0].clone();
    let t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let t2 = h.open_url(&main_lease, "https://example.org/two", "Two");
    let t3 = h.open_url(&main_lease, "https://example.org/three", "Three");
    // t3 is active; move non-active t2 out.
    assert_eq!(
        h.snapshot("main", &main_lease)
            .group
            .active_tab_id
            .as_deref(),
        Some(t3.as_str())
    );
    h.service.lock().session.tab_mut(&t2).unwrap().view_ready = true;
    mock.hold(&[t2.as_str()]);
    let prepared = prepare_main_transfer(&h, &main_lease, vec![t2.clone()], "detached", vec![]);
    let value = prepared.result.unwrap();
    let (target_window, target_lease) = mount_and_measure(&h, &value, "mount-inactive");
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str(), t1.as_str(), t3.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t3.as_str()),
        "moving a non-active tab keeps source selection"
    );
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(target_snapshot.group.tabs.len(), 1);
    assert_eq!(target_snapshot.group.tabs[0].id, t2);
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    assert_single_owner(&h, &t2, &target_window);

    // Now move active t3 out: source picks the successor at the same position.
    h.service.lock().session.tab_mut(&t3).unwrap().view_ready = true;
    mock.hold(&[t3.as_str()]);
    let prepared = prepare_main_transfer(&h, &main_lease, vec![t3.clone()], "detached", vec![]);
    let value = prepared.result.unwrap();
    let (target_window2, target_lease2) = mount_and_measure(&h, &value, "mount-active");
    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str(), t1.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(t1.as_str()),
        "closing/moving the active tab selects the same-position successor"
    );
    let target_snapshot = h.snapshot(&target_window2, &target_lease2);
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(t3.as_str())
    );
    assert_single_owner(&h, &t3, &target_window2);
    assert_single_owner(&h, &t2, &target_window);
    assert_single_owner(&h, &t1, "main");
}
