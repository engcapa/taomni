//! Layout, focus, move, close and zoom operations within a mounted tab group.

use super::*;

#[test]
fn a_superseded_layout_is_not_reported_as_applied_and_cannot_reveal_a_hidden_page() {
    let h = Harness::new();
    let lease = LeaseRef::from_mount(&h.open_main());
    let rect = BrowserRect {
        x: 8.0,
        y: 32.0,
        width: 630.0,
        height: 480.0,
    };
    let submit = |id: &str, seq, visible| {
        h.apply_raw(
            "main",
            &lease,
            0,
            id,
            BrowserAction::Layout(LayoutAction {
                rect: rect.clone(),
                visible,
                layout_seq: seq,
            }),
        )
        .unwrap()
    };
    let hidden = submit("current-hide", 4, false);
    assert!(hidden.accepted);
    assert_eq!(hidden.result.unwrap()["applied"], true);
    for (id, seq) in [("old-show", 3), ("duplicate-show", 4)] {
        let ignored = submit(id, seq, true);
        assert!(ignored.accepted, "Core received the layout command");
        assert_eq!(ignored.result.unwrap()["applied"], false);
        let inner = h.service.lock();
        let layout = inner
            .session
            .group(&lease.group_id)
            .unwrap()
            .layout
            .as_ref()
            .unwrap();
        assert!(!layout.visible);
        assert_eq!(layout.seq, 4);
    }
    assert_eq!(
        submit("fresh-show", 5, true).result.unwrap()["applied"],
        true
    );
}

#[test]
fn layout_find_focus_do_not_bump_revision_or_require_base_revision() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.snapshot("main", &lease).group.tabs[0].id.clone();
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url: "https://example.org/".into(),
    });
    let before = h.rev();
    h.events();

    // Layout ignores baseRevision, never bumps and emits no change event.
    let layout = h
        .apply_raw(
            "main",
            &lease,
            0,
            "req-layout",
            BrowserAction::Layout(LayoutAction {
                rect: BrowserRect {
                    x: 0.0,
                    y: 40.0,
                    width: 800.0,
                    height: 600.0,
                },
                visible: true,
                layout_seq: 2,
            }),
        )
        .unwrap();
    assert!(layout.accepted);
    assert_eq!(layout.revision, before);
    assert_eq!(h.rev(), before);
    assert!(h.events().is_empty());

    // Find ignores baseRevision and does not bump.
    let find = h
        .apply_raw(
            "main",
            &lease,
            0,
            "req-find",
            BrowserAction::Find {
                tab_id: tab_id.clone(),
                text: "hello".into(),
                direction: Some("next".into()),
                clear: Some(false),
            },
        )
        .unwrap();
    assert!(find.accepted);
    assert_eq!(h.rev(), before);

    // Find results and notices carry the current revision without bumping.
    h.events();
    h.drive(DriverEvent::FindResult {
        tab_id: tab_id.clone(),
        query: "hello".into(),
        matches: 3,
        current: 1,
        failed: false,
    });
    let events = h.events();
    let find_event = events
        .iter()
        .find(|event| event.payload["kind"] == "find")
        .expect("find delta");
    assert_eq!(find_event.payload["revision"], before);
    assert_eq!(find_event.payload["delta"]["matches"], 3);
    assert_eq!(h.rev(), before);

    // Focus chrome is accepted regardless of baseRevision; focus page needs a ready view.
    let focus = h
        .apply_raw(
            "main",
            &lease,
            0,
            "req-focus",
            BrowserAction::Focus {
                target: "chrome".into(),
                tab_id: None,
            },
        )
        .unwrap();
    assert!(focus.accepted);
    assert_eq!(h.rev(), before);
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Focus {
            target: "page".into(),
            tab_id: Some(tab_id.clone()),
        },
    );
    assert_eq!(error.code, ErrorCode::Unavailable);

    // Unknown focus target is rejected.
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Focus {
            target: "weird".into(),
            tab_id: None,
        },
    );
    assert_eq!(error.code, ErrorCode::PolicyDenied);
}

#[test]
fn select_move_pin_close_and_reopen_flow() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    let t3 = h.open_url(&lease, "https://example.org/three", "Three");
    let tabs: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert_eq!(tabs.len(), 4);
    assert_eq!(tabs[1], t1);
    assert_eq!(tabs[2], t2);
    assert_eq!(tabs[3], t3);

    // Select moves the active tab and emits a snapshot to the owning window only.
    h.events();
    let selected = h.apply("main", &lease, BrowserAction::Select { tab_id: t2.clone() });
    assert!(selected.accepted);
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    let events = h.events();
    assert!(events.iter().all(|event| event.target == "main"));
    assert!(last_snapshot_event(&events, "main").is_some());

    // Move reorders and keeps the selection.
    let moved = h.apply(
        "main",
        &lease,
        BrowserAction::Move {
            tab_id: t3.clone(),
            to_index: 1,
        },
    );
    assert!(moved.accepted);
    let order: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert_eq!(order[1], t3);
    assert_eq!(order[2], t1);
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );

    // Pin toggles and persists in the snapshot.
    let pinned = h.apply(
        "main",
        &lease,
        BrowserAction::Pin {
            tab_id: t1.clone(),
            pinned: None,
        },
    );
    assert!(pinned.accepted);
    assert!(h.tab("main", &lease, &t1).unwrap().pinned);
    let unpinned = h.apply(
        "main",
        &lease,
        BrowserAction::Pin {
            tab_id: t1.clone(),
            pinned: Some(false),
        },
    );
    assert!(unpinned.accepted);
    assert!(!h.tab("main", &lease, &t1).unwrap().pinned);

    // Closing an inactive tab keeps the active selection.
    let closed = h.apply("main", &lease, BrowserAction::Close { tab_id: t1.clone() });
    assert!(closed.accepted);
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    assert!(h.tab("main", &lease, &t1).is_none());

    // Closing the active tab selects the successor at the same position.
    let closed = h.apply("main", &lease, BrowserAction::Close { tab_id: t2.clone() });
    assert!(closed.accepted);
    let snapshot = h.snapshot("main", &lease);
    let remaining: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(remaining.contains(&t3.as_str()));
    assert!(snapshot.group.active_tab_id.is_some());
    assert_ne!(snapshot.group.active_tab_id.as_deref(), Some(t2.as_str()));

    // Close everything leaves a single blank new-tab page.
    let all = h.apply("main", &lease, BrowserAction::CloseAll);
    assert!(all.accepted);
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);

    // Reopen restores the most recently closed safe GET page.
    let reopened = h.apply("main", &lease, BrowserAction::Reopen);
    assert!(reopened.accepted);
    let value = reopened.result.unwrap();
    assert_eq!(value["reopened"], true);
    let tab_id = value["tabId"].as_str().unwrap();
    let tab = h.tab("main", &lease, tab_id).unwrap();
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/three")
    );
    assert_eq!(tab.title, "Three");

    // Reopen consumes the recently closed stack LIFO: t2 (closed active) then
    // t1 (closed inactive), then reports empty.
    let second = h.apply("main", &lease, BrowserAction::Reopen);
    assert!(second.accepted);
    assert_eq!(second.result.unwrap()["reopened"], true);
    let third = h.apply("main", &lease, BrowserAction::Reopen);
    assert!(third.accepted);
    assert_eq!(third.result.unwrap()["reopened"], true);
    let fourth = h.apply("main", &lease, BrowserAction::Reopen);
    assert!(fourth.accepted);
    assert_eq!(fourth.result.unwrap()["reopened"], false);
}

#[test]
fn close_others_and_close_right_keep_the_expected_tabs() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    let t3 = h.open_url(&lease, "https://example.org/three", "Three");
    // closeRight on t2 keeps 0..=t2 (blank + t1 + t2).
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::CloseRight { tab_id: t2.clone() },
    );
    assert!(result.accepted);
    let ids: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert!(!ids.contains(&t3));
    assert!(ids.contains(&t2));
    // Active was t3 (closed) → falls back to the reference tab t2.
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id.as_deref(),
        Some(t2.as_str())
    );
    // closeOthers on t2 keeps only t2.
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::CloseOthers { tab_id: t2.clone() },
    );
    assert!(result.accepted);
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(snapshot.group.tabs[0].id, t2);
    assert_eq!(snapshot.group.active_tab_id.as_deref(), Some(t2.as_str()));
    let _ = t1;
}

#[test]
fn zoom_steps_and_resets_within_bounds() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&lease, "https://example.org/zoom", "Zoom");
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Zoom {
            tab_id: t1.clone(),
            delta: Some(1),
            reset: None,
        },
    );
    assert_eq!(result.result.unwrap()["zoom"], 1.1);
    assert_eq!(h.tab("main", &lease, &t1).unwrap().zoom, 1.1);
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Zoom {
            tab_id: t1.clone(),
            delta: Some(-2),
            reset: None,
        },
    );
    assert_eq!(result.result.unwrap()["zoom"], 0.9);
    // Reset returns to 1.0; repeated up-steps clamp at 2.0.
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Zoom {
            tab_id: t1.clone(),
            delta: None,
            reset: Some(true),
        },
    );
    assert_eq!(result.result.unwrap()["zoom"], 1.0);
    for _ in 0..20 {
        let _ = h.apply(
            "main",
            &lease,
            BrowserAction::Zoom {
                tab_id: t1.clone(),
                delta: Some(1),
                reset: None,
            },
        );
    }
    assert_eq!(h.tab("main", &lease, &t1).unwrap().zoom, 2.0);
}

#[test]
fn missing_driver_never_acknowledges_a_history_submission() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = mount.snapshot.group.tabs[0].id.clone();
    assert!(h.service.lock().driver.is_none());
    let revision = h.rev();
    for action in [
        BrowserAction::Back {
            tab_id: tab_id.clone(),
        },
        BrowserAction::Forward {
            tab_id: tab_id.clone(),
        },
    ] {
        let error = h.apply_err("main", &lease, action);
        assert_eq!(error.code, ErrorCode::Unavailable);
        assert_eq!(
            error.detail_id.as_deref(),
            Some("history-driver-unavailable")
        );
        assert_eq!(h.rev(), revision);
        assert!(
            h.tab("main", &lease, &tab_id)
                .unwrap()
                .committed_url
                .is_none()
        );
    }
}
