//! S07 placeholder/merge regression tests (review round 2).
//!
//! Auto-placeholder blanks created by Core must never become a phantom extra
//! "New tab" when a detached group reattaches, while user-created, pinned,
//! address-edited and moved-with-group blanks are preserved.

use super::guard_support::*;
use super::harness::{Harness, LeaseRef};
use crate::browser::model::*;

fn request_open_web(h: &Harness, caller: &str, request_id: &str, url: &str) -> BrowserOpenResult {
    h.service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            BrowserOpenRequest {
                request_id: request_id.to_string(),
                source: "markdown-link".into(),
                resource: OpenResource::Web {
                    url: url.to_string(),
                },
            },
        )
        .unwrap()
}

fn request_open_home(h: &Harness, caller: &str, request_id: &str) -> BrowserOpenResult {
    h.service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            BrowserOpenRequest {
                request_id: request_id.to_string(),
                source: "primary-rail".into(),
                resource: OpenResource::Home,
            },
        )
        .unwrap()
}

fn enable_test_engine(h: &Harness) {
    {
        let mut inner = h.service.lock();
        inner.session.load_schedule.test_engine_ready = true;
    }
    h.service
        .prepare_route(&h.db, &h.vault)
        .expect("prepare route");
}

fn load_counts<S: AsRef<str>>(h: &Harness, tab_ids: &[S]) -> Vec<usize> {
    let inner = h.service.lock();
    tab_ids
        .iter()
        .map(|id| {
            inner
                .session
                .load_schedule
                .test_loads
                .iter()
                .filter(|record| record.tab_id.as_str() == id.as_ref())
                .count()
        })
        .collect()
}

/// Move `tab_ids` from the mounted main window to a new detached window whose
/// shell then mounts and measures, mirroring the real app (no transfer id is
/// passed to `browser_open`; Core matches the window/group).
fn move_to_detached(
    h: &Harness,
    main_lease: &LeaseRef,
    tab_ids: Vec<String>,
    mount_id: &str,
) -> (String, LeaseRef) {
    let prepared = h.apply(
        "main",
        main_lease,
        BrowserAction::TransferPrepare {
            tab_ids,
            target: "detached".into(),
            docs: Vec::new(),
        },
    );
    assert!(prepared.accepted, "detached prepare: {prepared:?}");
    let value = prepared.result.unwrap();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let target_mount = h.open_window(&target_window, mount_id, None);
    let target_lease = LeaseRef::from_mount(&target_mount);
    assert!(
        h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1))
            .accepted
    );
    (target_window, target_lease)
}

fn hidden_layout(seq: u64) -> BrowserAction {
    BrowserAction::Layout(LayoutAction {
        rect: BrowserRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        },
        visible: false,
        layout_seq: seq,
    })
}

#[test]
fn unmounted_main_reattach_preserves_ids_and_adds_no_extra_blank_tab() {
    let h = Harness::new();
    enable_test_engine(&h);
    // 009 R4: two links open in main while the browser surface mounts.
    let first = request_open_web(&h, "main", "s07-open-1", "https://example.org/one");
    let t1 = first.tab_id.clone().expect("first tab");
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let main_group = main_lease.group_id.clone();
    assert!(
        h.apply("main", &main_lease, layout(1000.0, 650.0, 1))
            .accepted
    );
    h.finish_load(&t1, "https://example.org/one", "Page error");
    let second = request_open_web(&h, "main", "s07-open-2", "https://example.org/two");
    let t2 = second.tab_id.clone().expect("second tab");
    h.finish_load(&t2, "https://example.org/two", "Page error");
    let initial_ids = ids_of(&h, "main", &main_lease);
    assert_eq!(initial_ids, vec![t1.clone(), t2.clone()]);
    assert!(
        !h.snapshot("main", &main_lease)
            .group
            .tabs
            .iter()
            .any(|tab| tab.phase == TabPhase::Blank),
        "opening URLs creates no placeholder"
    );

    // Whole-group move: main group stays empty and keeps its ID.
    let (target_window, target_lease) = move_to_detached(
        &h,
        &main_lease,
        vec![t1.clone(), t2.clone()],
        "s07-det-mount",
    );
    let main_after_move = h.snapshot("main", &main_lease);
    assert_eq!(main_after_move.group.id, main_group);
    assert!(main_after_move.group.tabs.is_empty());
    assert_eq!(
        ids_of(&h, &target_window, &target_lease),
        vec![t1.clone(), t2.clone()]
    );

    // Main window switches to Explorer and releases its browser lease.
    h.service
        .browser_release(None, "main", &main_lease.lease_id, main_lease.epoch)
        .unwrap();
    assert!(h.lease("main").is_none());

    // A controlled Markdown link in main opens Page B in the mounted detached
    // window (main is empty), taking the detached group to three tabs.
    let third = request_open_web(&h, "main", "s07-open-3", "https://example.org/b");
    let pb = third.tab_id.clone().expect("page b tab");
    assert_eq!(third.disposition, OpenDisposition::Focused);
    h.finish_load(&pb, "https://example.org/b", "Page B");
    assert_eq!(
        ids_of(&h, &target_window, &target_lease),
        vec![t1.clone(), t2.clone(), pb.clone()]
    );
    let loads_before = load_counts(&h, &[&t1, &t2, &pb]);
    assert_eq!(loads_before, vec![1, 1, 1]);

    // Reattach the whole detached group to the unmounted main window.
    let reattach = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone(), t2.clone(), pb.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(reattach.accepted, "reattach: {reattach:?}");
    let reattach_value = reattach.result.unwrap();
    assert_eq!(reattach_value["targetWindow"], "main");
    assert_eq!(reattach_value["targetGroupId"], main_group.as_str());
    assert_eq!(
        reattach_value["tabIds"],
        serde_json::json!([t1.clone(), t2.clone(), pb.clone()])
    );
    // A Home/rail open request while the merge target is pending must target
    // main and must not add a placeholder to the empty target group.
    let home_pending = request_open_home(&h, "main", "s07-home-pending");
    assert_eq!(home_pending.disposition, OpenDisposition::Opened);
    {
        let inner = h.service.lock();
        let group = inner.session.group(&main_group).expect("main group");
        assert!(
            group.tabs.is_empty(),
            "pending merge target must not get a placeholder"
        );
    }
    // The main shell reveals the browser (browser_open) before measuring.
    let remount = h.open("main", "s07-main-remount");
    let lease2 = LeaseRef::from_mount(&remount);
    let snap = h.snapshot("main", &lease2);
    assert_eq!(snap.group.id, main_group);
    assert!(
        snap.group.tabs.is_empty(),
        "transfer target mount must not create a placeholder"
    );
    assert_eq!(
        load_counts(&h, &[&t1, &t2, &pb]),
        loads_before,
        "mount replays no page loads"
    );

    // Measuring commits the merge: exactly the three moved tabs, original IDs
    // and order preserved, Page B active.
    assert!(h.apply("main", &lease2, layout(1000.0, 650.0, 2)).accepted);
    let snap = h.snapshot("main", &lease2);
    assert_eq!(snap.group.id, main_group);
    assert_eq!(
        ids_of(&h, "main", &lease2),
        vec![t1.clone(), t2.clone(), pb.clone()]
    );
    assert_eq!(snap.group.active_tab_id.as_deref(), Some(pb.as_str()));
    assert_eq!(
        load_counts(&h, &[&t1, &t2, &pb]),
        loads_before,
        "merge replays no moved page"
    );
    assert!(
        h.service.lock().session.group(&target_window).is_none(),
        "source detached group closed after commit"
    );
    assert_eq!(pending_transfer_guards(&h), 0);

    // Rail browser entry after reattach reuses the active page (still 3 tabs).
    let home_after = request_open_home(&h, "main", "s07-home-after");
    assert_eq!(home_after.disposition, OpenDisposition::Opened);
    assert_eq!(
        ids_of(&h, "main", &lease2),
        vec![t1.clone(), t2.clone(), pb.clone()]
    );

    // Local HTML opens as the 4th tab; an internal link opens the 5th.
    let grant = h.grant_local(
        "main",
        "browser-link.html",
        "<html><body>local</body></html>",
    );
    let local = request_and_open_local(&h, &lease2, &grant, "s07-local");
    assert_eq!(
        ids_of(&h, "main", &lease2),
        vec![t1.clone(), t2.clone(), pb.clone(), local.id.clone()]
    );
    let link = request_open_web(
        &h,
        "main",
        "s07-internal",
        "https://example.org/b?internal=1",
    );
    let link_id = link.tab_id.expect("internal link tab");
    let snapshot = h.snapshot("main", &lease2);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(ids.len(), 5);
    assert_eq!(
        ids,
        vec![
            t1.as_str(),
            t2.as_str(),
            pb.as_str(),
            local.id.as_str(),
            link_id.as_str()
        ]
    );
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(link_id.as_str())
    );
    assert_eq!(
        load_counts(&h, &[&t1, &t2, &pb, &link_id]),
        vec![1, 1, 1, 1]
    );
}

#[test]
fn mounted_main_unused_placeholder_is_replaced_by_reattach() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let placeholder = ids_of(&h, "main", &lease).remove(0);
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);

    let (target_window, target_lease) =
        move_to_detached(&h, &lease, vec![t1.clone(), t2.clone()], "s07-mounted-det");
    assert_eq!(ids_of(&h, "main", &lease), vec![placeholder.clone()]);

    // Reattach into the still-mounted, measured main window: the unused
    // placeholder is replaced instead of receiving an extra tab beside it.
    let reattach = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone(), t2.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(reattach.accepted, "reattach: {reattach:?}");
    let snap = h.snapshot("main", &lease);
    assert_eq!(ids_of(&h, "main", &lease), vec![t1.clone(), t2.clone()]);
    assert_eq!(snap.group.active_tab_id.as_deref(), Some(t2.as_str()));
    assert!(
        h.tab("main", &lease, &placeholder).is_none(),
        "unused auto placeholder consumed"
    );
    assert_single_owner(&h, &t1, "main");
    assert_single_owner(&h, &t2, "main");
}

#[test]
fn existing_content_and_user_created_pinned_edited_blanks_survive_reattach() {
    let h = Harness::new();
    let first = request_open_web(&h, "main", "s07-user-1", "https://example.org/base");
    let base = first.tab_id.expect("base tab");
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);
    h.finish_load(&base, "https://example.org/base", "Base");
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");

    // User-created blank (+ button), pinned blank, and an address-edited blank.
    let user_blank = create_blank(&h, &lease);
    let pinned_blank = create_blank(&h, &lease);
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Pin {
                tab_id: pinned_blank.clone(),
                pinned: Some(true),
            },
        )
        .accepted
    );
    let edited_blank = create_blank(&h, &lease);
    let navigate = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: edited_blank.clone(),
            url: "https://example.org/draft".into(),
        },
    );
    assert!(navigate.accepted, "edited blank navigate: {navigate:?}");

    let (target_window, target_lease) =
        move_to_detached(&h, &lease, vec![t1.clone(), t2.clone()], "s07-user-det");
    assert_eq!(
        ids_of(&h, "main", &lease),
        vec![
            base.clone(),
            user_blank.clone(),
            pinned_blank.clone(),
            edited_blank.clone()
        ]
    );

    let reattach = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone(), t2.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(reattach.accepted, "reattach: {reattach:?}");
    let snap = h.snapshot("main", &lease);
    assert_eq!(
        ids_of(&h, "main", &lease),
        vec![
            base.clone(),
            user_blank.clone(),
            pinned_blank.clone(),
            edited_blank.clone(),
            t1.clone(),
            t2.clone()
        ]
    );
    assert_eq!(snap.group.active_tab_id.as_deref(), Some(t2.as_str()));
    let by_id = |id: &str| snap.group.tabs.iter().find(|tab| tab.id == id).unwrap();
    // User-created blank still has no title, URL or pinned state and stays.
    let blank = by_id(&user_blank);
    assert_eq!(blank.phase, TabPhase::Blank);
    assert!(blank.committed_url.is_none() && blank.pending_url.is_none());
    assert!(!blank.pinned);
    // Pinned blank is preserved together with its pinned state.
    assert_eq!(by_id(&pinned_blank).phase, TabPhase::Blank);
    assert!(by_id(&pinned_blank).pinned);
    // Address-edited blank keeps its edited target and is not consumed.
    assert_eq!(
        by_id(&edited_blank).pending_url.as_deref(),
        Some("https://example.org/draft")
    );
    assert_ne!(by_id(&edited_blank).phase, TabPhase::Blank);
    assert_eq!(by_id(&base).phase, TabPhase::Ready);
}

#[test]
fn reattach_rollback_preserves_original_target_set_then_retry_commits() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let placeholder = ids_of(&h, "main", &lease).remove(0);
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);
    let (target_window, target_lease) =
        move_to_detached(&h, &lease, vec![t1.clone(), t2.clone()], "s07-rollback-det");
    assert_eq!(ids_of(&h, "main", &lease), vec![placeholder.clone()]);

    // Main is mounted but has no measurable surface yet, so a reattach waits
    // for measurement instead of committing immediately.
    assert!(h.apply("main", &lease, hidden_layout(2)).accepted);
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone(), t2.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let transfer_id = prepared.result.unwrap()["transferId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        ids_of(&h, "main", &lease),
        vec![placeholder.clone()],
        "uncommitted reattach leaves the original target set"
    );

    let aborted = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferAbort {
            transfer_id: transfer_id.clone(),
        },
    );
    assert_eq!(aborted.result.unwrap()["aborted"], true);
    // Rollback restores both sides exactly: placeholder stays in main, moved
    // tabs stay in the detached group, and no placeholder leaks into source.
    let main_snap = h.snapshot("main", &lease);
    assert_eq!(ids_of(&h, "main", &lease), vec![placeholder.clone()]);
    assert_eq!(
        main_snap.group.active_tab_id.as_deref(),
        Some(placeholder.as_str())
    );
    assert_eq!(
        ids_of(&h, &target_window, &target_lease),
        vec![t1.clone(), t2.clone()]
    );
    assert_eq!(pending_transfer_guards(&h), 0);
    assert!(h.service.lock().session.transfers.is_empty());
    {
        let inner = h.service.lock();
        let tab = inner.session.tab(&placeholder).expect("placeholder kept");
        assert!(tab.is_unused_placeholder());
    }

    // Retry after rollback: measure main so the transfer commits and consumes
    // the unused placeholder exactly once.
    let retried = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone(), t2.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(retried.accepted, "retry prepare: {retried:?}");
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 3)).accepted);
    let snap = h.snapshot("main", &lease);
    assert_eq!(ids_of(&h, "main", &lease), vec![t1.clone(), t2.clone()]);
    assert_eq!(snap.group.active_tab_id.as_deref(), Some(t2.as_str()));
    assert!(h.tab("main", &lease, &placeholder).is_none());
    assert!(h.service.lock().session.group(&target_window).is_none());
}

#[test]
fn reattach_into_recreated_main_group_adds_no_placeholder() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let old_main_group = lease.group_id.clone();
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);
    let (target_window, target_lease) = move_to_detached(
        &h,
        &lease,
        vec![t1.clone(), t2.clone()],
        "s07-recreated-det",
    );
    h.service
        .browser_release(None, "main", &lease.lease_id, lease.epoch)
        .unwrap();
    // Simulate the source main group having been dropped while main was
    // unmounted (the reattach must recreate it cleanly).
    {
        let mut inner = h.service.lock();
        inner.session.remove_group(&old_main_group);
    }
    let reattach = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone(), t2.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(reattach.accepted, "reattach: {reattach:?}");
    let value = reattach.result.unwrap();
    let new_main_group = value["targetGroupId"].as_str().unwrap().to_string();
    assert_ne!(new_main_group, old_main_group);
    {
        let inner = h.service.lock();
        let group = inner
            .session
            .group(&new_main_group)
            .expect("new main group");
        assert!(group.tabs.is_empty(), "recreated target group starts empty");
    }
    let remount = h.open("main", "s07-recreated-main");
    let lease2 = LeaseRef::from_mount(&remount);
    let snap = h.snapshot("main", &lease2);
    assert_eq!(snap.group.id, new_main_group);
    assert!(snap.group.tabs.is_empty());
    assert!(h.apply("main", &lease2, layout(1000.0, 650.0, 2)).accepted);
    let snap = h.snapshot("main", &lease2);
    assert_eq!(ids_of(&h, "main", &lease2), vec![t1.clone(), t2.clone()]);
    assert_eq!(snap.group.active_tab_id.as_deref(), Some(t2.as_str()));
}

#[test]
fn system_close_merge_preserves_existing_content_and_user_blank() {
    let h = Harness::new();
    let first = request_open_web(&h, "main", "s07-sys-1", "https://example.org/base");
    let base = first.tab_id.expect("base tab");
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let main_group = lease.group_id.clone();
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);
    h.finish_load(&base, "https://example.org/base", "Base");
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    let user_blank = create_blank(&h, &lease);

    let (target_window, target_lease) =
        move_to_detached(&h, &lease, vec![t2.clone()], "s07-sys-det");
    assert_eq!(
        ids_of(&h, "main", &lease),
        vec![base.clone(), t1.clone(), user_blank.clone()]
    );
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 2)).accepted);
    {
        let mut inner = h.service.lock();
        let closing = h
            .service
            .start_merge_to_main_inner(&mut inner, None, &target_window);
        assert!(!closing);
    }
    h.service.flush();
    let snap = h.snapshot("main", &lease);
    assert_eq!(snap.group.id, main_group);
    assert_eq!(
        ids_of(&h, "main", &lease),
        vec![base.clone(), t1.clone(), user_blank.clone(), t2.clone()]
    );
    assert_eq!(snap.group.active_tab_id.as_deref(), Some(t2.as_str()));
    assert_eq!(
        snap.group
            .tabs
            .iter()
            .filter(|tab| tab.phase == TabPhase::Blank)
            .count(),
        1,
        "only the user-created blank remains"
    );
    assert_eq!(
        snap.group
            .tabs
            .iter()
            .find(|tab| tab.id == user_blank)
            .unwrap()
            .phase,
        TabPhase::Blank
    );
    assert!(h.service.lock().session.group(&target_window).is_none());
    let _ = target_lease;
}

#[test]
fn auto_placeholder_moved_with_group_is_not_consumed_by_restore() {
    // Run 1 creates a pending restore generation.
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let base = h.open_url(&lease, "https://example.org/base", "Base");
    h.exit_clean().unwrap();
    h.restart();

    // Run 2 starts with an auto placeholder and a pending prompt.
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let placeholder = ids_of(&h, "main", &lease).remove(0);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);
    let (target_window, target_lease) = move_to_detached(
        &h,
        &lease,
        vec![placeholder.clone(), t1.clone()],
        "s07-moved-det",
    );
    {
        let inner = h.service.lock();
        let moved = inner.session.tab(&placeholder).expect("moved placeholder");
        assert!(
            !moved.is_unused_placeholder(),
            "moving a blank with its group makes it user-owned"
        );
    }
    // Reattach to main and then restore the old pending generation: the moved
    // blank must survive because it was moved with its group.
    let reattach = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![placeholder.clone(), t1.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(reattach.accepted, "reattach: {reattach:?}");
    assert_eq!(
        ids_of(&h, "main", &lease),
        vec![placeholder.clone(), t1.clone()]
    );
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    assert!(restored.accepted, "restore: {restored:?}");
    assert_eq!(restored.result.unwrap()["restored"], 1);
    let snapshot = h.snapshot("main", &lease);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(ids.contains(&placeholder.as_str()), "moved blank preserved");
    assert!(ids.contains(&t1.as_str()));
    assert!(ids.contains(&base.as_str()));
    assert_eq!(snapshot.group.tabs[0].id, placeholder);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);
}

#[test]
fn reopen_replaces_only_auto_placeholder_and_keeps_user_created_blank() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let placeholder = h.snapshot("main", &lease).group.tabs[0].id.clone();
    // Create a user blank, then close the auto placeholder so only the user
    // blank remains (no placeholder is recreated while tabs exist).
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: None,
            active: Some(false),
            pinned: None,
            background: None,
        },
    );
    let user_blank = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Close {
                tab_id: placeholder.clone(),
            },
        )
        .accepted
    );
    let ids: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert_eq!(ids, vec![user_blank.clone()]);

    let one = h.open_url(&lease, "https://example.org/one", "One");
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Close {
                tab_id: one.clone()
            },
        )
        .accepted
    );
    let reopened = h.apply("main", &lease, BrowserAction::Reopen);
    assert_eq!(reopened.result.unwrap()["reopened"], true);
    let snapshot = h.snapshot("main", &lease);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(
        ids.contains(&user_blank.as_str()),
        "reopen keeps a user-created blank tab"
    );
    assert!(!ids.contains(&placeholder.as_str()));
    assert_eq!(ids.len(), 2);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);
    assert_eq!(
        snapshot.group.tabs[1].pending_url.as_deref(),
        Some("https://example.org/one")
    );
    assert_eq!(snapshot.group.tabs[1].phase, TabPhase::Loading);
}

#[test]
fn tab_claim_keeps_occupied_placeholder_through_merge_and_reopen() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let placeholder = h.snapshot("main", &lease).group.tabs[0].id.clone();
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 1)).accepted);
    let (target_window, target_lease) =
        move_to_detached(&h, &lease, vec![t1.clone()], "s08-claim-det");
    // Main is back to its auto placeholder; the user types an address draft
    // into it, which claims ownership without navigating.
    let claimed = h.apply(
        "main",
        &lease,
        BrowserAction::TabClaim {
            tab_id: placeholder.clone(),
        },
    );
    assert_eq!(claimed.result.unwrap()["claimed"], true);
    assert!(h.apply("main", &lease, layout(1000.0, 650.0, 2)).accepted);
    // Reattach merges the moved tab back: the occupied placeholder is kept.
    let prepared = h.apply(
        &target_window,
        &target_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone()],
            target: "main".into(),
            docs: Vec::new(),
        },
    );
    assert!(prepared.accepted, "reattach prepare: {prepared:?}");
    let ids: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert!(ids.contains(&placeholder));
    assert!(ids.contains(&t1));
    {
        let inner = h.service.lock();
        let tab = inner
            .session
            .tab(&placeholder)
            .expect("occupied placeholder kept");
        assert!(!tab.is_unused_placeholder());
        assert_eq!(tab.phase, TabPhase::Blank);
        assert!(tab.pending_url.is_none());
    }
    // Reopening a recently closed page also keeps the occupied placeholder.
    let closed = h.open_url(&lease, "https://example.org/two", "Two");
    assert!(
        h.apply("main", &lease, BrowserAction::Close { tab_id: closed })
            .accepted
    );
    let reopened = h.apply("main", &lease, BrowserAction::Reopen);
    assert_eq!(reopened.result.unwrap()["reopened"], true);
    let ids: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert!(ids.contains(&placeholder));
}
