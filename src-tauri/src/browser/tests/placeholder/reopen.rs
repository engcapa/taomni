//! Moved and claimed placeholders during restore, merge and reopen.

use super::*;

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
