use super::harness::{Harness, LeaseRef, last_snapshot_event};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use crate::browser::session_tab_support::TestLoadRecord;
use crate::browser::store::now_ms;

#[test]
fn open_is_idempotent_and_returns_one_blank_tab() {
    let h = Harness::new();
    let first = h.open_main();
    assert_eq!(first.epoch, 1);
    assert_eq!(first.snapshot.group.window_label, "main");
    assert_eq!(first.snapshot.group.tabs.len(), 1);
    assert_eq!(first.snapshot.group.tabs[0].kind, TabKind::Web);
    assert_eq!(first.snapshot.group.tabs[0].phase, TabPhase::Blank);
    let lease = LeaseRef::from_mount(&first);
    // Same mountId is idempotent: same lease, same group, no extra tab.
    let second = h.open_main();
    assert_eq!(second.lease_id, first.lease_id);
    assert_eq!(second.group_id, first.group_id);
    assert_eq!(second.snapshot.group.tabs.len(), 1);
    // A new mount replaces the old lease; the old lease is stale.
    let remount = h.open("main", "mount-main-2");
    assert_ne!(remount.lease_id, first.lease_id);
    assert_eq!(remount.snapshot.group.tabs.len(), 1);
    let error = h
        .service
        .browser_snapshot("main", &lease.lease_id, lease.epoch)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    // A second window mount on the same group is not allowed via groupId mismatch.
    assert!(
        h.service
            .browser_snapshot("main", &remount.lease_id, remount.epoch)
            .is_ok()
    );
}

#[test]
fn stale_leases_epochs_and_released_leases_are_rejected() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let ready = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: None,
            active: None,
            pinned: None,
            background: None,
        },
    );
    assert!(ready.accepted);

    // Wrong lease id.
    let mut wrong = lease.clone();
    wrong.lease_id = "lease-does-not-exist".into();
    let error = h
        .service
        .browser_snapshot("main", &wrong.lease_id, wrong.epoch)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("lease"));

    // Wrong epoch.
    let error = h
        .apply_raw(
            "main",
            &lease,
            h.rev(),
            "req-epoch",
            BrowserAction::CloseAll,
        )
        .err();
    assert!(error.is_none());
    let mut old_epoch = lease.clone();
    old_epoch.epoch = 99;
    let error = h.apply_err("main", &old_epoch, BrowserAction::CloseAll);
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("epoch"));

    // Wrong window for a bound lease.
    let error = h.apply_err("browser-other", &lease, BrowserAction::CloseAll);
    assert_eq!(error.code, ErrorCode::StaleOwner);

    // Release is idempotent and makes the lease stale.
    h.service
        .browser_release(None, "main", &lease.lease_id, lease.epoch)
        .unwrap();
    h.service
        .browser_release(None, "main", &lease.lease_id, lease.epoch)
        .unwrap();
    let error = h.apply_err("main", &lease, BrowserAction::CloseAll);
    assert_eq!(error.code, ErrorCode::StaleOwner);
}

#[test]
fn create_navigate_and_driver_events_update_tab_and_history() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.events();
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/a".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    assert!(result.accepted);
    let tab_id = result.result.as_ref().unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Loading);
    assert_eq!(tab.pending_url.as_deref(), Some("https://example.org/a"));
    assert!(tab.committed_url.is_none());
    // Events are directed to the main window only.
    let events = h.events();
    assert!(!events.is_empty());
    assert!(events.iter().all(|event| event.target == "main"));
    assert!(events.iter().any(|event| event.name == "browser://change"
        && event.payload["kind"] == "tab"
        && event.payload["tabId"] == tab_id.as_str()));

    // Engine commit/finish events drive authoritative state and history.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/a".into(),
        is_main_frame: true,
        method: None,
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadCommitted {
        tab_id: tab_id.clone(),
        url: "https://example.org/a".into(),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.committed_url.as_deref(), Some("https://example.org/a"));
    assert_eq!(tab.phase, TabPhase::Loading);
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url: "https://example.org/a".into(),
    });
    h.drive(DriverEvent::TitleChanged {
        tab_id: tab_id.clone(),
        title: "  Example\u{202e} Page ".into(),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.title, "Example Page");
    assert_eq!(tab.committed_url.as_deref(), Some("https://example.org/a"));
    assert!(tab.pending_url.is_none());

    // History contains the committed top-level GET visit exactly once.
    let history = h.apply(
        "main",
        &lease,
        BrowserAction::HistoryRead {
            cursor: None,
            limit: None,
            query: None,
            site: None,
        },
    );
    let entries = history.result.unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["url"], "https://example.org/a");
    assert_eq!(entries[0]["title"], "Example Page");

    // A page-initiated navigation (e.g. link click) starts a new nav generation.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/b".into(),
        is_main_frame: true,
        method: None,
        user_gesture: true,
        is_redirect: false,
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.nav_id, 2);
    assert_eq!(tab.pending_url.as_deref(), Some("https://example.org/b"));
    assert_eq!(tab.committed_url.as_deref(), Some("https://example.org/a"));

    // Load failure keeps committedUrl and records an error; history is not extended.
    h.drive(DriverEvent::LoadFailed {
        tab_id: tab_id.clone(),
        url: "https://example.org/b".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::TlsFailed, false).detail("certificate"),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.error.as_ref().unwrap().code, ErrorCode::TlsFailed);
    assert_eq!(tab.committed_url.as_deref(), Some("https://example.org/a"));
    let history = h.apply(
        "main",
        &lease,
        BrowserAction::HistoryRead {
            cursor: None,
            limit: None,
            query: None,
            site: None,
        },
    );
    assert_eq!(
        history.result.unwrap()["entries"].as_array().unwrap().len(),
        1
    );

    // Crash maps to crashed/ENGINE_CRASHED.
    h.drive(DriverEvent::ProcessTerminated {
        tab_id: tab_id.clone(),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Crashed);
    assert_eq!(tab.error.as_ref().unwrap().code, ErrorCode::EngineCrashed);
}

#[test]
fn navigation_actions_validate_urls_and_route_failures_fail_closed() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: None,
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = result.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    // Invalid explicit URLs never navigate.
    for bad in [
        "javascript:alert(1)",
        "https://user:pass@example.org/",
        "file:///etc/passwd",
        "not a url",
        "http://tauri.localhost/",
    ] {
        let error = h.apply_err(
            "main",
            &lease,
            BrowserAction::Navigate {
                tab_id: tab_id.clone(),
                url: bad.into(),
            },
        );
        assert!(
            matches!(error.code, ErrorCode::InvalidUrl | ErrorCode::PolicyDenied),
            "{bad} -> {error:?}"
        );
    }
    // Valid navigate starts loading.
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/x".into(),
        },
    );
    assert!(result.accepted);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Loading);
    assert_eq!(tab.pending_url.as_deref(), Some("https://example.org/x"));

    // A complete custom proxy route that cannot resolve fails closed: the
    // preference write is rejected and the last confirmed value is kept.
    let mut prefs = crate::browser::preferences::read_preferences(&h.db).unwrap();
    prefs.network = BrowserNetworkPreferences {
        mode: "custom".into(),
        custom: crate::proxy::AppProxyConfig {
            enabled: true,
            mode: "manual".into(),
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 3128,
            password_ref: "vault:missing-secret".into(),
            ..Default::default()
        },
    };
    let error = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, prefs.revision, &prefs)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(
        crate::browser::preferences::read_preferences(&h.db)
            .unwrap()
            .network
            .mode,
        "none"
    );
}

#[test]
fn incomplete_custom_proxy_saves_but_navigation_fails_closed() {
    let h = Harness::with_preferences(|prefs| {
        prefs.network = BrowserNetworkPreferences {
            mode: "custom".into(),
            custom: crate::proxy::AppProxyConfig {
                enabled: true,
                mode: "manual".into(),
                kind: "http".into(),
                host: String::new(),
                port: 3128,
                ..Default::default()
            },
        };
    });
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert!(error.retryable);
    // No tab was created for the failed navigation.
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);
}

#[test]
fn base_revision_conflicts_and_request_id_idempotency() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let base = h.rev();
    let created = h.apply_at(
        "main",
        &lease,
        base,
        BrowserAction::Create {
            url: None,
            active: None,
            pinned: None,
            background: None,
        },
    );
    assert!(created.accepted);
    let revision_after = created.revision;
    assert_eq!(revision_after, base + 1);
    let tab_count = h.snapshot("main", &lease).group.tabs.len();
    assert_eq!(tab_count, 2);

    // Stale baseRevision: rejected as conflict with the current revision, no mutation.
    let conflict = h
        .apply_raw("main", &lease, base, "req-stale", BrowserAction::CloseAll)
        .unwrap();
    assert!(!conflict.accepted);
    assert_eq!(conflict.revision, revision_after);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), 2);

    // Duplicate request id returns the original result even with a stale base.
    let replay = h
        .apply_raw(
            "main",
            &lease,
            revision_after,
            "req-dup",
            BrowserAction::Create {
                url: None,
                active: None,
                pinned: None,
                background: None,
            },
        )
        .unwrap();
    assert!(replay.accepted);
    let after_first = h.snapshot("main", &lease).group.tabs.len();
    let mut stale_lease = lease.clone();
    stale_lease.epoch = lease.epoch;
    let again = h
        .apply_raw(
            "main",
            &stale_lease,
            base,
            "req-dup",
            BrowserAction::Create {
                url: None,
                active: None,
                pinned: None,
                background: None,
            },
        )
        .unwrap();
    assert!(again.accepted);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), after_first);
    assert_eq!(again.revision, replay.revision);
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
fn stop_and_reload_follow_driver_events() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, "https://example.org/slow", "Slow");
    let _ = tab_id;
    let stopping = h.apply(
        "main",
        &lease,
        BrowserAction::Stop {
            tab_id: tab_id.clone(),
        },
    );
    assert!(stopping.accepted);
    assert_eq!(stopping.result.unwrap()["stopping"], false); // not loading (no native driver in tests)
    // Simulate a driver load start then cancellation: phase becomes stopped.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/next".into(),
        is_main_frame: true,
        method: None,
        user_gesture: false,
        is_redirect: false,
    });
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );
    h.drive(DriverEvent::LoadFailed {
        tab_id: tab_id.clone(),
        url: "https://example.org/next".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Cancelled, false).detail("stopped"),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Stopped);
    assert!(tab.error.is_none());
    // Reload of a committed page is requested through the driver path.
    let reload = h.apply(
        "main",
        &lease,
        BrowserAction::Reload {
            tab_id: tab_id.clone(),
        },
    );
    assert!(reload.accepted);
}

#[test]
fn vault_lock_blocks_navigation_and_hides_work() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, "https://example.org/a", "A");
    h.service.on_vault_locked();
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/b".into(),
        },
    );
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("vault-locked"));
    assert!(error.retryable);
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/c".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    assert_eq!(error.detail_id.as_deref(), Some("vault-locked"));
    // Closing tabs remains possible while locked.
    let closed = h.apply("main", &lease, BrowserAction::Close { tab_id });
    assert!(closed.accepted);
}

#[test]
fn new_tab_requests_from_driver_make_targeted_notices_and_tabs() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let opener = h.open_url(&lease, "https://example.org/opener", "Opener");
    h.events();
    for (source, gesture, dependent) in [
        ("closed", true, false),
        (opener.as_str(), false, false),
        (opener.as_str(), true, true),
    ] {
        h.drive(DriverEvent::NewWindowRequest {
            tab_id: source.into(),
            url: "https://example.org/rejected".into(),
            method: "GET".into(),
            user_gesture: gesture,
            opener: dependent,
        });
        assert_eq!(h.snapshot("main", &lease).group.tabs.len(), 2);
    }
    h.events();
    h.drive(DriverEvent::NewWindowBlocked {
        tab_id: opener.clone(),
        url: "https://example.org/unknown".into(),
        reason: "unknown-method".into(),
    });
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .unwrap();
    assert_eq!(notice.payload["delta"]["code"], "new-window-unknown");
    // An independent gesture GET popup opens a new tab in the same window.
    h.drive(DriverEvent::NewWindowRequest {
        tab_id: opener.clone(),
        url: "https://example.org/popup".into(),
        method: "GET".into(),
        user_gesture: true,
        opener: false,
    });
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 3);
    let popup = snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.pending_url.as_deref() == Some("https://example.org/popup"))
        .unwrap();
    assert_eq!(popup.phase, TabPhase::Loading);
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(popup.id.as_str())
    );

    // Blocked popup: notice code "popup-blocked" targeted at the owner window.
    h.events();
    h.drive(DriverEvent::NewWindowBlocked {
        tab_id: opener.clone(),
        url: "https://example.org/blocked".into(),
        reason: "popup".into(),
    });
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("notice event");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "popup-blocked");
    assert_eq!(
        notice.payload["delta"]["url"],
        "https://example.org/blocked"
    );
    assert_eq!(notice.payload["delta"]["action"], "openExternal");

    // POST popup maps to new-window-post.
    h.drive(DriverEvent::NewWindowBlocked {
        tab_id: opener.clone(),
        url: "https://example.org/post".into(),
        reason: "post".into(),
    });
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .unwrap();
    assert_eq!(notice.payload["delta"]["code"], "new-window-post");

    // External protocol / permission notices use the UI codes.
    h.drive(DriverEvent::ExternalProtocol {
        tab_id: opener.clone(),
        scheme: "mailto".into(),
    });
    h.drive(DriverEvent::PermissionDenied {
        tab_id: opener.clone(),
        kind: "geolocation".into(),
    });
    let events = h.events();
    let codes: Vec<String> = events
        .iter()
        .filter(|event| event.payload["kind"] == "notice")
        .map(|event| {
            event.payload["delta"]["code"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    assert!(codes.contains(&"external-protocol".to_string()));
    assert!(codes.contains(&"permission-denied".to_string()));

    // Native keyboard commands are forwarded to the owning window's shell.
    h.drive(DriverEvent::Command {
        tab_id: opener.clone(),
        command: "browser.location".into(),
    });
    let events = h.events();
    let command = events
        .iter()
        .find(|event| event.name == "browser://command")
        .expect("command event");
    assert_eq!(command.target, "main");
    assert_eq!(command.payload["command"], "browser.location");
    assert_eq!(command.payload["tabId"], opener.as_str());

    // A blocked non-GET download produces a download-post notice.
    h.drive(DriverEvent::DownloadRequested {
        tab_id: opener.clone(),
        url: "https://example.org/download".into(),
        method: "POST".into(),
        suggested_name: "file.bin".into(),
        size: None,
        mime: None,
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::ManagedGet,
        final_url: Some("https://example.org/download".into()),
        status: Some(200),
        engine_transfer_id: None,
    });
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .unwrap();
    assert_eq!(notice.payload["delta"]["code"], "download-post");
    assert_eq!(notice.payload["delta"]["action"], "open-system");
    assert_eq!(
        notice.payload["delta"]["url"],
        "https://example.org/download"
    );

    // Download interception rejections carry a return-to-origin action and a
    // stable reason; no task/offer is created and credentials/URLs stay safe.
    for (reason, code) in [
        ("auth-required", "download-auth-required"),
        ("login-page", "download-login-page"),
        ("unsupported-response", "download-unsupported"),
    ] {
        h.drive(DriverEvent::DownloadRejected {
            tab_id: opener.clone(),
            url: "https://example.org/auth/download".into(),
            reason: reason.into(),
        });
        let events = h.events();
        let notice = events
            .iter()
            .find(|event| event.payload["kind"] == "notice")
            .expect("download rejection notice");
        assert_eq!(notice.payload["delta"]["code"], code, "reason {reason}");
        assert_eq!(notice.payload["delta"]["detailId"], reason);
        assert_eq!(notice.payload["delta"]["action"], "open-system");
        assert_eq!(
            notice.payload["delta"]["url"],
            "https://example.org/auth/download"
        );
    }
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.offers.is_empty() && snapshot.downloads.is_empty());

    // One-time/signed download URLs must not leak their query/token into the
    // renderer notice; only the origin/path is exposed.
    h.drive(DriverEvent::DownloadRejected {
        tab_id: opener.clone(),
        url: "https://example.org/auth/download?token=secret-value#frag".into(),
        reason: "one-time-url".into(),
    });
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("one-time rejection notice");
    assert_eq!(notice.payload["delta"]["detailId"], "one-time-url");
    assert_eq!(
        notice.payload["delta"]["url"],
        "https://example.org/auth/download"
    );
    let serialized = notice.payload.to_string();
    assert!(!serialized.contains("secret-value"));
}
