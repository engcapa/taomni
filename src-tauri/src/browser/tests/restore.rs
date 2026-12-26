use super::harness::{Harness, LeaseRef};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use crate::browser::paths;
use crate::browser::service::on_profile_restored;

mod txn;
mod version_conflict;

#[test]
fn clean_exit_restore_loads_only_last_active_and_keeps_others_deferred() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    let t3 = h.open_url(&lease, "https://example.org/three", "Three");
    // Add a local HTML tab and open it.
    let grant = h.grant_local("main", "report.html", "<html><body>report</body></html>");
    let opened = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "local-1".into(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    let local_tab = opened.tab_id.unwrap();
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(local_tab.clone()),
            grant_id: grant.grant_id.clone(),
            request_id: None,
        }),
    );
    // Last active page is web tab t2.
    let _ = h.apply("main", &lease, BrowserAction::Select { tab_id: t2.clone() });
    h.exit_clean().unwrap();
    h.restart();

    // First browser entry after restart: only a blank page, no old loads and a
    // pending restore prompt with all restorable entries.
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);
    let pending = snapshot.pending_restore.expect("pending restore");
    assert_eq!(pending.total_restorable, 4);
    assert!(!pending.prompt_dismissed);
    assert_eq!(pending.entries.len(), 4);
    let generation = pending.generation;
    assert!(
        pending
            .entries
            .iter()
            .all(|entry| entry.status == RestoreStatus::Restorable)
    );

    // Wrong generation (e.g. repeated click from a stale prompt) is a no-op.
    let stale = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore {
            generation: Some(generation + 100),
        },
    );
    assert_eq!(stale.result.unwrap()["stale"], true);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());

    // Explicit restore: the placeholder blank new-tab page is replaced; restored
    // tabs keep checkpoint order; only the last active page loads.
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore {
            generation: Some(generation),
        },
    );
    assert!(restored.accepted);
    let value = restored.result.unwrap();
    assert_eq!(value["restored"], 4);
    assert_eq!(value["skipped"], 0);
    assert_eq!(value["activeTabId"], t2.as_str());
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.pending_restore.is_none());
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(ids.len(), 4);
    assert_eq!(ids[0], t1.as_str());
    assert_eq!(ids[1], t2.as_str());
    assert_eq!(ids[2], t3.as_str());
    assert_eq!(ids[3], local_tab.as_str());
    assert_eq!(snapshot.group.active_tab_id.as_deref(), Some(t2.as_str()));
    let by_id = |id: &str| snapshot.group.tabs.iter().find(|tab| tab.id == id).unwrap();
    let active = by_id(&t2);
    assert_eq!(active.phase, TabPhase::Loading);
    assert_eq!(
        active.pending_url.as_deref(),
        Some("https://example.org/two")
    );
    assert_eq!(active.title, "Two");
    assert!(active.committed_url.is_none());
    assert_eq!(by_id(&t1).phase, TabPhase::Deferred);
    assert_eq!(
        by_id(&t1).pending_url.as_deref(),
        Some("https://example.org/one")
    );
    assert_eq!(by_id(&t3).phase, TabPhase::Deferred);
    let local = by_id(&local_tab);
    assert_eq!(local.kind, TabKind::Local);
    assert!(local.local.as_ref().unwrap().needs_open);
    assert!(local.local.as_ref().unwrap().preview.is_none());
    // The local file is never auto-opened: no preview, needsOpen card only.

    // Completing the active page's load records history for it only.
    h.finish_load(&t2, "https://example.org/two", "Two");
    let active = h.tab("main", &lease, &t2).unwrap();
    assert_eq!(active.phase, TabPhase::Ready);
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
    // History persists across restart: run 1 recorded one/two/three, and the
    // restored active page (two) adds its own visit at ready.
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0]["url"], "https://example.org/two");
}

#[test]
fn restore_replaces_only_auto_placeholder_and_keeps_user_blanks() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.pending_restore.is_some());
    let placeholder = snapshot.group.tabs[0].id.clone();
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);

    // User-created blank, pinned blank and address-edited blank coexist with
    // the pending restore prompt.
    let create_blank = || -> String {
        h.apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: None,
                active: Some(false),
                pinned: None,
                background: None,
            },
        )
        .result
        .unwrap()["tabId"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let user_blank = create_blank();
    let pinned_blank = create_blank();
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
    let edited_blank = create_blank();
    let edited_url = "https://example.org/draft";
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Navigate {
                tab_id: edited_blank.clone(),
                url: edited_url.into(),
            },
        )
        .accepted
    );

    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    assert!(restored.accepted);
    assert_eq!(restored.result.unwrap()["restored"], 1);
    let snapshot = h.snapshot("main", &lease);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(
        !ids.contains(&placeholder.as_str()),
        "unused auto placeholder is consumed by restore"
    );
    assert!(
        ids.contains(&user_blank.as_str()),
        "user-created blank kept"
    );
    assert!(ids.contains(&pinned_blank.as_str()), "pinned blank kept");
    assert!(ids.contains(&edited_blank.as_str()), "edited blank kept");
    assert!(ids.contains(&one.as_str()));
    assert_eq!(ids.last(), Some(&one.as_str()), "restored page appended");
    let by_id = |id: &str| snapshot.group.tabs.iter().find(|tab| tab.id == id).unwrap();
    assert_eq!(by_id(&user_blank).phase, TabPhase::Blank);
    assert!(by_id(&user_blank).pending_url.is_none());
    assert!(!by_id(&user_blank).pinned);
    assert!(by_id(&pinned_blank).pinned);
    assert_eq!(
        by_id(&edited_blank).pending_url.as_deref(),
        Some(edited_url)
    );
    assert_eq!(by_id(&one).phase, TabPhase::Loading);
    assert_eq!(snapshot.group.active_tab_id.as_deref(), Some(one.as_str()));
}

#[test]
fn defer_keeps_pending_across_restart_and_discard_clears_it() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    let deferred = h.apply("main", &lease, BrowserAction::SessionDefer);
    assert_eq!(deferred.result.unwrap()["deferred"], true);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.expect("pending kept");
    assert!(pending.prompt_dismissed);
    assert_eq!(pending.entries.len(), 1);
    // "暂不恢复" does not overwrite the pending set on exit.
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.expect("pending still present");
    assert!(!pending.prompt_dismissed);
    assert_eq!(pending.entries.len(), 1);
    let discarded = h.apply("main", &lease, BrowserAction::SessionDiscard);
    assert_eq!(discarded.result.unwrap()["discarded"], true);
    assert!(h.snapshot("main", &lease).pending_restore.is_none());
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_none());
}

#[test]
fn restore_merges_with_pages_opened_before_restore_and_dedupes_urls() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    // Open a new page before restoring: it must be preserved.
    let fresh = h.open_url(&lease, "https://example.org/fresh", "Fresh");
    // Restore: existing new page first, restored entry appended; active becomes
    // the restored last-active page.
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    let value = restored.result.unwrap();
    assert_eq!(value["restored"], 1);
    let snapshot = h.snapshot("main", &lease);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(ids.len(), 2); // fresh + restored one
    assert!(ids.contains(&fresh.as_str()));
    assert!(ids.contains(&one.as_str()));
    assert_eq!(snapshot.group.active_tab_id.as_deref(), Some(one.as_str()));
    assert_eq!(
        h.tab("main", &lease, &one).unwrap().phase,
        TabPhase::Loading
    );
    assert_eq!(
        h.tab("main", &lease, &fresh).unwrap().phase,
        TabPhase::Ready
    );

    // Second scenario: same URL already open before restore → deduped.
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let existing = h.open_url(&lease, "https://example.org/one", "One again");
    assert_ne!(existing, one);
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    let value = restored.result.unwrap();
    assert_eq!(value["restored"], 0);
    assert_eq!(value["skipped"], 1);
    // The restored entry is deduped against the already-open URL; the existing
    // tab becomes the active page and no duplicate is created.
    assert_eq!(value["activeTabId"], existing.as_str());
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1); // existing one
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(existing.as_str())
    );
    assert!(snapshot.group.tabs.iter().all(|tab| tab.id != one));
}

#[test]
fn previous_pending_merges_with_new_working_set_on_restart() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    let two = h.open_url(&lease, "https://example.org/two", "Two");
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: one.clone(),
        },
    );
    h.exit_clean().unwrap();
    h.restart();

    // Run 2: defer the old set, then browse a new page and exit cleanly.
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.unwrap();
    assert_eq!(pending.entries.len(), 2);
    let _ = h.apply("main", &lease, BrowserAction::SessionDefer);
    let three = h.open_url(&lease, "https://example.org/three", "Three");
    h.exit_clean().unwrap();
    h.restart();

    // Run 3: fresh working entries come first; old pending entries follow,
    // deduped by page ID/target; global last active page wins.
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.expect("merged pending");
    assert_eq!(pending.total_restorable, 3);
    let restored_ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(
        restored_ids,
        vec![three.as_str(), one.as_str(), two.as_str()]
    );
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    let value = restored.result.unwrap();
    assert_eq!(value["restored"], 3);
    assert_eq!(value["activeTabId"], three.as_str());
    let snapshot = h.snapshot("main", &lease);
    let active = snapshot.group.active_tab_id.unwrap();
    assert_eq!(active, three);
    let by_id = |id: &str| snapshot.group.tabs.iter().find(|tab| tab.id == id).unwrap();
    assert_eq!(by_id(&three).phase, TabPhase::Loading);
    assert_eq!(by_id(&one).phase, TabPhase::Deferred);
    assert_eq!(by_id(&two).phase, TabPhase::Deferred);
}

#[test]
fn explicit_close_does_not_resurrect_tabs() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    let two = h.open_url(&lease, "https://example.org/two", "Two");
    h.exit_clean().unwrap();
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    assert!(h.tab("main", &lease, &one).is_some());
    assert!(h.tab("main", &lease, &two).is_some());
    // Explicitly close both restored tabs before exiting.
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::Close {
            tab_id: one.clone(),
        },
    );
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::Close {
            tab_id: two.clone(),
        },
    );
    assert!(h.tab("main", &lease, &one).is_none());
    assert!(h.tab("main", &lease, &two).is_none());
    h.exit_clean().unwrap();
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.pending_restore.is_none());
    assert_eq!(snapshot.group.tabs.len(), 1);
    // The closed pages remain available only via "reopen closed tab".
    let reopen = h.apply("main", &lease, BrowserAction::Reopen);
    assert_eq!(reopen.result.unwrap()["reopened"], true);
}

#[test]
fn post_and_sensitive_entries_are_listed_unrestorable_and_never_replayed() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let good = h.open_url(&lease, "https://example.org/one", "One");
    // A POST form result tab.
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: None,
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let post_tab = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    h.drive(DriverEvent::LoadStarted {
        tab_id: post_tab.clone(),
        url: "https://example.org/checkout".into(),
        is_main_frame: true,
        method: Some("POST".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadCommitted {
        tab_id: post_tab.clone(),
        url: "https://example.org/checkout".into(),
    });
    h.drive(DriverEvent::LoadFinished {
        tab_id: post_tab.clone(),
        url: "https://example.org/checkout".into(),
    });
    h.drive(DriverEvent::TitleChanged {
        tab_id: post_tab.clone(),
        title: "Checkout".into(),
    });
    assert_eq!(
        h.tab("main", &lease, &post_tab).unwrap().phase,
        TabPhase::Ready
    );
    // A sensitive URL that should never be persisted in clear.
    let sensitive = h
        .apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: None,
                active: Some(false),
                pinned: None,
                background: None,
            },
        )
        .result
        .unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    {
        let mut inner = h.service.lock();
        let tab = inner.session.tab_mut(&sensitive).unwrap();
        tab.pending_url = Some("https://user:pass@example.org/secret".into());
    }
    h.exit_clean().unwrap();
    // Raw checkpoint bytes never contain sensitive URLs or POST targets.
    let raw = std::fs::read(paths::browsing_db_path(&h.paths)).unwrap();
    let raw_text = String::from_utf8_lossy(&raw);
    assert!(!raw_text.contains("checkout"));
    assert!(!raw_text.contains("user:pass"));
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.expect("pending");
    assert_eq!(pending.total_restorable, 1);
    let post = pending
        .entries
        .iter()
        .find(|entry| entry.id == post_tab)
        .expect("post entry");
    assert_eq!(post.status, RestoreStatus::Unrestorable);
    assert_eq!(post.reason.as_deref(), Some("method-post"));
    assert!(post.url.is_none());
    let sens = pending
        .entries
        .iter()
        .find(|entry| entry.id == sensitive)
        .expect("sensitive entry");
    assert_eq!(sens.status, RestoreStatus::Unrestorable);
    assert_eq!(sens.reason.as_deref(), Some("sensitive-url"));
    assert!(sens.url.is_none());

    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    let value = restored.result.unwrap();
    assert_eq!(value["restored"], 1);
    assert_eq!(value["skipped"], 2);
    let snapshot = h.snapshot("main", &lease);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert!(ids.contains(&good.as_str()));
    assert!(!ids.contains(&post_tab.as_str()));
    assert!(!ids.contains(&sensitive.as_str()));
}

#[test]
fn corrupt_checkpoint_is_isolated_and_readable_pending_survives() {
    // Corrupt working row: isolated, notice emitted, no restore prompt.
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    {
        let conn = rusqlite::Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
        conn.execute(
            "UPDATE checkpoints SET payload_enc = 'v1:AAAA' WHERE id = 1",
            [],
        )
        .unwrap();
    }
    h.restart();
    h.events();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_none());
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("corrupt notice");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "STORAGE_FAILED");
    assert_eq!(notice.payload["delta"]["detailId"], "checkpoint-corrupt");
    let conn = rusqlite::Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
    let isolated: i64 = conn
        .query_row("SELECT COUNT(*) FROM corrupted_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(isolated >= 1);

    // Corrupt working row while a valid pending set exists: pending survives.
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    let _ = h.apply("main", &lease, BrowserAction::SessionDefer);
    {
        let conn = rusqlite::Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO checkpoints
                (id, schema, generation, clean_exit, payload_enc, extras_enc, degraded, updated_at)
             VALUES (1, 1, 9, 0, 'v1:AAAA', '', NULL, 0)",
            [],
        )
        .unwrap();
    }
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.expect("pending survives");
    assert_eq!(pending.entries.len(), 1);
    assert_eq!(pending.entries[0].id, one);
}

#[test]
fn key_unavailable_blocks_sensitive_save_and_reports_unrecoverable() {
    let mut h = Harness::new();
    // Break the local key before the browser ever opens: an invalid key file
    // must never be overwritten and sensitive data must not be written in clear.
    let private = paths::private_dir(&h.paths);
    std::fs::create_dir_all(&private).unwrap();
    let key_path = paths::key_path(&h.paths);
    std::fs::write(&key_path, b"short").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Owner-only permissions so the failure reason is the invalid key
        // itself (too short), not insecure permissions.
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.events();
    let tab_id = h.open_url(&lease, "https://example.org/secret?token=abc", "Secret");
    let _ = tab_id;
    // The history write failed closed and surfaced a retryable notice.
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| {
            event.payload["kind"] == "notice"
                && event.payload["delta"]["detailId"] == "key-unavailable"
        })
        .expect("key notice");
    assert_eq!(notice.payload["delta"]["code"], "STORAGE_FAILED");
    assert_eq!(notice.payload["delta"]["action"], "retry");
    // Reading history fails closed with the key-unavailable reason instead of
    // pretending the history is empty.
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::HistoryRead {
            cursor: None,
            limit: None,
            query: None,
            site: None,
        },
    );
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("key-unavailable"));
    // Clean exit degrades to a marker (no plaintext) instead of hanging exit.
    h.exit_clean().unwrap();
    assert_eq!(std::fs::read(paths::key_path(&h.paths)).unwrap(), b"short");
    // Nothing sensitive hit disk in clear.
    let raw = String::from_utf8_lossy(&std::fs::read(paths::browsing_db_path(&h.paths)).unwrap())
        .to_string();
    assert!(!raw.contains("secret"));
    h.restart();
    h.events();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_none());
    let events = h.events();
    assert!(events.iter().any(|event| event.payload["kind"] == "notice"
        && event.payload["delta"]["detailId"] == "key-unavailable"));
}

#[test]
fn backup_restore_clears_old_restore_state_and_marks_site_clear() {
    let mut h = Harness::new();
    let identity = h.service.identity_list().unwrap().default_id;
    h.paths = crate::browser::identity::storage::scoped_paths(&h.paths, &identity).unwrap();
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    // A backup restore rotates the profile generation and clears restore state.
    on_profile_restored(&h.paths.data);
    h.service.lock().site_clear_pending = true;
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_none());
    // Site data clear is marked pending for a retryable clear.
    assert!(h.service.lock().site_clear_pending);
    // Generation sync detects a rotated `.profile-state.json` and invalidates
    // leases/pending for the old generation.
    let runtime = crate::browser::BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let service = runtime.service_for("main").unwrap();
    let mount = service
        .browser_open(None, &h.db, &h.vault, "main", "m1", None, None, Some(1))
        .unwrap();
    let lease = LeaseRef::from_mount(&mount);
    std::fs::write(
        h.paths.data.join(".profile-state.json"),
        r#"{"formatVersion":1,"generation":"22222222-2222-4222-8222-222222222222"}"#,
    )
    .unwrap();
    assert_eq!(
        runtime.sync_generation(),
        "22222222-2222-4222-8222-222222222222"
    );
    let error = service
        .browser_snapshot("main", &lease.lease_id, lease.epoch)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert!(service.lock().session.leases.is_empty());
    assert!(service.lock().pending.is_none());
}
