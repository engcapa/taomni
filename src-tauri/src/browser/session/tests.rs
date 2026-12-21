use crate::browser::model::*;

use super::*;

fn session_with_tabs() -> (SessionState, String) {
    let mut session = SessionState::new();
    let group_id = session.create_group(GroupKind::Main, MAIN_WINDOW);
    let group = session.group_mut(&group_id).unwrap();
    let mut first = TabState::blank();
    first.id = "t1".into();
    let mut second = TabState::blank();
    second.id = "t2".into();
    let mut third = TabState::blank();
    third.id = "t3".into();
    group.tabs = vec![first, second, third];
    group.active_tab_id = Some("t2".into());
    session.touch_active(&group_id, Some("t2".into()));
    (session, group_id)
}

#[test]
fn closing_active_tab_picks_same_position_then_last() {
    let (session, _) = session_with_tabs();
    let group = session.main_group().unwrap();
    assert_eq!(
        successor_after_close(&group.tabs, 1, Some("t2")).as_deref(),
        Some("t3")
    );
    assert_eq!(
        successor_after_close(&group.tabs, 2, Some("t3")).as_deref(),
        Some("t2")
    );
    // Closing an inactive tab keeps the active selection.
    assert_eq!(
        successor_after_close(&group.tabs, 0, Some("t2")).as_deref(),
        Some("t2")
    );
    // Closing the only tab yields none.
    assert_eq!(successor_after_close(&group.tabs[..1], 0, Some("t1")), None);
}

#[test]
fn checkpoint_keeps_only_safe_get_pages_and_marks_others_unrestorable() {
    let mut session = SessionState::new();
    let group_id = session.create_group(GroupKind::Main, MAIN_WINDOW);
    let group = session.group_mut(&group_id).unwrap();
    let mut ready = TabState::web(
        Some("https://example.org/a".into()),
        "A".into(),
        TabPhase::Ready,
        false,
        1.0,
    );
    ready.id = "ready".into();
    ready.committed_url = Some("https://example.org/a".into());
    ready.nav_committed = true;
    ready.nav_method_known = true;
    ready.committed_method_known = true;
    let mut post = TabState::web(
        Some("https://example.org/checkout".into()),
        "Checkout".into(),
        TabPhase::Ready,
        false,
        1.0,
    );
    post.id = "post".into();
    post.committed_url = Some("https://example.org/checkout".into());
    post.nav_committed = true;
    post.committed_method = Some("POST".into());
    post.nav_method = Some("POST".into());
    let mut sensitive = TabState::blank();
    sensitive.id = "sens".into();
    sensitive.pending_url = Some("https://user:pass@example.org/x".into());
    let deferred = TabState::web(
        Some("https://example.org/deferred".into()),
        "Deferred".into(),
        TabPhase::Deferred,
        true,
        1.25,
    );
    let mut deferred = deferred;
    deferred.id = "deferred".into();
    deferred.nav_method_known = true;
    let blank = TabState::blank();
    group.tabs = vec![ready, post, sensitive, deferred, blank];
    group.active_tab_id = Some("deferred".into());
    session.touch_active(&group_id, Some("deferred".into()));
    let checkpoint = session.build_working_checkpoint(4, false);
    let payload = checkpoint.groups[0].clone();
    assert_eq!(payload.tabs.len(), 4);
    let entries = restore_entries_from_checkpoint(&checkpoint.groups);
    let status = |id: &str| {
        entries
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| (entry.status, entry.reason.clone()))
    };
    assert_eq!(status("ready"), Some((RestoreStatus::Restorable, None)));
    assert_eq!(
        status("post"),
        Some((RestoreStatus::Unrestorable, Some("method-post".into())))
    );
    assert_eq!(
        status("sens"),
        Some((RestoreStatus::Unrestorable, Some("sensitive-url".into())))
    );
    assert_eq!(status("deferred"), Some((RestoreStatus::Restorable, None)));
    assert!(entries.iter().all(|entry| entry.id != "blank"));
    assert_eq!(checkpoint.last_group_id.as_deref(), Some(group_id.as_str()));
    assert_eq!(checkpoint.active_tab_id.as_deref(), Some("deferred"));
}

#[test]
fn group_order_places_main_first_then_detached_by_creation() {
    let mut session = SessionState::new();
    let detached_first = session.create_group(
        GroupKind::Detached,
        "browser-11111111-1111-4111-8111-111111111111",
    );
    let main = session.create_group(GroupKind::Main, MAIN_WINDOW);
    let detached_second = session.create_group(
        GroupKind::Detached,
        "browser-22222222-2222-4222-8222-222222222222",
    );
    let order: Vec<String> = session
        .group_order()
        .into_iter()
        .map(|index| session.groups[index].id.clone())
        .collect();
    assert_eq!(order, vec![main.clone(), detached_first, detached_second]);
    assert_eq!(session.group(&main).unwrap().window_label, "main");
    assert!(
        session
            .group_for_window("browser-22222222-2222-4222-8222-222222222222")
            .is_some()
    );
    assert!(session.group_for_window("browser-unknown").is_none());
}

#[test]
fn transfer_locking_and_epoch_invalidation() {
    let (mut session, _group_id) = session_with_tabs();
    let transfer = TransferState {
        id: "xfer-1".into(),
        operation_id: "op-1".into(),
        source_window: MAIN_WINDOW.into(),
        source_group_id: session.main_group().unwrap().id.clone(),
        source_lease_id: String::new(),
        source_epoch: 0,
        target_window: "browser-aaaa".into(),
        target_group_id: "grp-target".into(),
        target_kind: GroupKind::Detached,
        tab_ids: vec!["t2".into()],
        source_active_id: Some("t2".into()),
        phase: TransferPhase::Preparing,
        target_mounted: false,
        target_ready_signal: false,
        created_at: 0,
        created_target_window: false,
        created_target_group: false,
        close_source_on_commit: false,
    };
    session.transfers.push(transfer);
    assert!(session.transfer_locking("t2").is_some());
    assert!(session.transfer_locking("t1").is_none());
    let epoch = session.epoch;
    session.invalidate();
    assert_eq!(session.epoch, epoch + 1);
    assert!(session.transfers.is_empty());
    assert!(session.leases.is_empty());
}

#[test]
fn zoom_and_methods_normalize() {
    assert_eq!(clamp_zoom(9.0), MAX_ZOOM);
    assert_eq!(clamp_zoom(0.1), MIN_ZOOM);
    assert_eq!(clamp_zoom(f64::NAN), DEFAULT_ZOOM);
    assert!(is_get_method(None));
    assert!(is_get_method(Some("get")));
    assert!(!is_get_method(Some("POST")));
    assert_eq!(normalize_method(Some("get".into())), None);
    assert_eq!(normalize_method(Some("post".into())), Some("POST".into()));
}

#[test]
fn local_checkpoint_round_trips_path_and_metadata() {
    let mut session = SessionState::new();
    let group_id = session.create_group(GroupKind::Main, MAIN_WINDOW);
    let group = session.group_mut(&group_id).unwrap();
    let mut tab = TabState::web(None, "Report".into(), TabPhase::Deferred, true, 1.25);
    tab.id = "local-1".into();
    tab.kind = TabKind::Local;
    tab.local = Some(LocalTabState::restored(
        "/tmp/report.html".into(),
        "Report",
        Some("read-only".into()),
        "local".into(),
        true,
    ));
    group.tabs = vec![tab];
    group.active_tab_id = Some("local-1".into());
    session.touch_active(&group_id, Some("local-1".into()));
    let checkpoint = session.build_working_checkpoint(2, true);
    let entries = restore_entries_from_checkpoint(&checkpoint.groups);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, TabKind::Local);
    assert_eq!(entries[0].path.as_deref(), Some("/tmp/report.html"));
    assert_eq!(entries[0].source.as_deref(), Some("local"));
    assert_eq!(entries[0].read_only_reason.as_deref(), Some("read-only"));
    assert_eq!(entries[0].status, RestoreStatus::Restorable);
    assert!(entries[0].url.is_none());
}

#[test]
fn find_local_tab_matches_canonical_path_and_identity() {
    let mut session = SessionState::new();
    let group_id = session.create_group(GroupKind::Main, MAIN_WINDOW);
    let group = session.group_mut(&group_id).unwrap();
    let mut tab = TabState::blank();
    tab.id = "loc".into();
    tab.kind = TabKind::Local;
    let mut local =
        LocalTabState::restored("/tmp/doc.html".into(), "Doc", None, "local".into(), true);
    local.identity_key = Some("id-1".into());
    tab.local = Some(local);
    group.tabs.push(tab);
    assert_eq!(
        session.find_local_tab("/tmp/doc.html", Some("id-1"), None),
        Some((MAIN_WINDOW.to_string(), "loc".to_string()))
    );
    assert_eq!(
        session.find_local_tab("/tmp/doc.html", Some("id-2"), None),
        None
    );
    assert_eq!(session.find_local_tab("/tmp/other.html", None, None), None);
}

#[test]
fn unknown_method_is_not_history_replay_or_checkpoint_get() {
    let mut tab = TabState::web(
        Some("https://example.org/unknown".into()),
        "Unknown".into(),
        TabPhase::Loading,
        false,
        1.0,
    );
    tab.id = "unknown".into();
    tab.begin_navigation_known(None, false);
    tab.pending_url = Some("https://example.org/unknown".into());
    assert!(!tab.is_navigation_get());
    assert!(matches!(
        checkpoint_tab(&tab),
        Some(CheckpointTab::Unrestorable { .. })
    ));
    tab.phase = TabPhase::Failed;
    let retry = tab.retry_target().expect("retry target");
    assert!(!retry.replayable);
    assert_eq!(retry.method, None);

    // Explicitly known GET remains replayable and checkpointable.
    let mut get = TabState::web(
        Some("https://example.org/get".into()),
        "Get".into(),
        TabPhase::Loading,
        false,
        1.0,
    );
    get.id = "get".into();
    get.begin_navigation_known(Some("GET".into()), true);
    get.pending_url = Some("https://example.org/get".into());
    assert!(get.is_navigation_get());
    assert!(matches!(
        checkpoint_tab(&get),
        Some(CheckpointTab::Web { .. })
    ));
    get.phase = TabPhase::Failed;
    assert!(get.retry_target().expect("retry").replayable);
}
