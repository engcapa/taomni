//! Transactional startup migration, explicit restore, defer/discard and
//! abnormal-exit recovery tests at the service/SQLite boundary (R09).

use super::super::harness::{Harness, LeaseRef};
use crate::browser::checkpoint::PendingData;
use crate::browser::checkpoint::faults::{self, FaultPoint};
use crate::browser::history::HistoryStore;
use crate::browser::model::*;
use crate::browser::paths;
use crate::browser::session_restore::{reset_restore_load_attempts, restore_load_attempts};
use rusqlite::{Connection, OptionalExtension};

pub(super) fn raw_working(h: &Harness) -> Option<(i64, i64, bool)> {
    let conn = Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
    conn.query_row(
        "SELECT schema, generation, clean_exit FROM checkpoints WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0)),
    )
    .optional()
    .unwrap()
}

fn raw_pending(h: &Harness) -> Option<(i64, i64)> {
    let conn = Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
    conn.query_row(
        "SELECT schema, generation FROM pending_restore WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .unwrap()
}

/// Drain the test driver-boundary load trace recorded by `load_tab_view`.
pub(super) fn take_driver_loads(h: &Harness) -> Vec<String> {
    let mut inner = h.service.lock();
    inner
        .session
        .load_schedule
        .test_loads
        .drain(..)
        .map(|record| record.tab_id)
        .collect()
}

fn entry(id: &str, url: &str) -> RestoreEntry {
    RestoreEntry {
        id: id.into(),
        kind: TabKind::Web,
        title: id.into(),
        url: Some(url.into()),
        path: None,
        pinned: false,
        zoom: 1.0,
        status: RestoreStatus::Restorable,
        reason: None,
        read_only_reason: None,
        source: None,
    }
}

/// Run 1 opens two pages and exits cleanly; run 2 defers the pending set,
/// opens a fresh page and exits cleanly, leaving both a pending row and a
/// working row on disk for run 3's startup migration.
fn seed_pending_and_working() -> Harness {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/one", "One");
    let two = h.open_url(&lease, "https://example.org/two", "Two");
    let _ = h.apply("main", &lease, BrowserAction::Select { tab_id: two });
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    h.open_url(&lease, "https://example.org/fresh", "Fresh");
    h.exit_clean().unwrap();
    h.restart();
    h
}

#[test]
fn startup_migration_faults_keep_old_generations_and_retry_merges_once() {
    for point in [
        FaultPoint::StartupWritePending,
        FaultPoint::StartupDeleteWorking,
        FaultPoint::StartupCommit,
    ] {
        let h = seed_pending_and_working();
        let old_pending = raw_pending(&h).expect("old pending row");
        let old_working = raw_working(&h).expect("old working row");
        assert!(old_working.2, "fresh working row came from clean exit");
        faults::clear();
        faults::fail_next(point);

        // Startup migration fails; no service becomes started and old storage
        // rows stay in place.
        let error = h.service.ensure_started().unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        assert!(!h.service.lock().started, "{point:?}");
        assert_eq!(raw_pending(&h), Some(old_pending), "{point:?}");
        assert_eq!(raw_working(&h), Some(old_working), "{point:?}");

        // Reopen storage: old pending generation is still readable and the
        // old working generation was not overwritten by an empty set.
        let mut inspect = HistoryStore::open(&h.paths).unwrap();
        let stored = inspect.load_pending().unwrap().unwrap().unwrap();
        assert_eq!(stored.generation, old_pending.1 as u64, "{point:?}");
        let urls: Vec<&str> = stored
            .entries
            .iter()
            .filter_map(|e| e.url.as_deref())
            .collect();
        assert_eq!(
            urls,
            ["https://example.org/one", "https://example.org/two"],
            "{point:?}"
        );
        drop(inspect);

        // Retry with a brand-new service: migration commits, merges/dedupes
        // the old pending set and the fresh working generation once.
        let mut h = h;
        h.restart();
        h.service.lock().session.load_schedule.test_loads.clear();
        let mount = h.open_main();
        let lease = LeaseRef::from_mount(&mount);
        let snapshot = h.snapshot("main", &lease);
        let pending = snapshot.pending_restore.expect("prompt after retry");
        let urls: Vec<&str> = pending
            .entries
            .iter()
            .filter_map(|e| e.url.as_deref())
            .collect();
        assert_eq!(
            urls,
            [
                "https://example.org/fresh",
                "https://example.org/one",
                "https://example.org/two"
            ],
            "{point:?}"
        );
        let mut unique = urls.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), urls.len(), "{point:?}: each page once");
        assert!(pending.generation > old_pending.1 as u64, "{point:?}");
        assert!(raw_working(&h).is_none(), "{point:?}");
        assert!(raw_pending(&h).is_some(), "{point:?}");
        // Still zero site loads before the user confirms.
        assert!(take_driver_loads(&h).is_empty(), "{point:?}");
        assert_eq!(snapshot.group.tabs.len(), 1, "{point:?}");
        assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank, "{point:?}");
    }
}

pub(super) struct RestoreSeed {
    pub(super) h: Harness,
    pub(super) lease: LeaseRef,
    pub(super) pending_generation: u64,
    pub(super) fresh_id: String,
    pub(super) one_id: String,
    pub(super) two_id: String,
    pub(super) working_generation: i64,
}

pub(super) fn seed_restore_with_fresh_page() -> RestoreSeed {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let one = h.open_url(&lease, "https://example.org/one", "One");
    let two = h.open_url(&lease, "https://example.org/two", "Two");
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: two.clone(),
        },
    );
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let pending_generation = h
        .snapshot("main", &lease)
        .pending_restore
        .expect("pending prompt")
        .generation;
    let fresh = h.open_url(&lease, "https://example.org/fresh", "Fresh");
    let working_generation = raw_working(&h).expect("fresh working row").1;
    RestoreSeed {
        h,
        lease,
        pending_generation,
        fresh_id: fresh,
        one_id: one,
        two_id: two,
        working_generation,
    }
}

#[test]
fn restore_faults_keep_prompt_old_tabs_and_generation_then_commit_loads_active_once() {
    for point in [
        FaultPoint::RestoreWriteWorking,
        FaultPoint::RestoreDeletePending,
        FaultPoint::RestoreCommit,
    ] {
        let RestoreSeed {
            h,
            lease,
            pending_generation,
            fresh_id,
            one_id,
            two_id,
            working_generation,
        } = seed_restore_with_fresh_page();
        let before = h.snapshot("main", &lease);
        let before_ids: Vec<String> = before.group.tabs.iter().map(|tab| tab.id.clone()).collect();
        reset_restore_load_attempts();
        let _ = take_driver_loads(&h);
        faults::clear();
        faults::fail_next(point);

        let error = h
            .apply_raw(
                "main",
                &lease,
                h.rev(),
                "restore-fault",
                BrowserAction::SessionRestore {
                    generation: Some(pending_generation),
                },
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        // Nothing was loaded before the failed transaction committed.
        assert_eq!(restore_load_attempts(), 0, "{point:?}");
        assert!(take_driver_loads(&h).is_empty(), "{point:?}");

        // In-memory state is replaced only after commit: prompt, generation,
        // tabs and the fresh page are unchanged.
        let after = h.snapshot("main", &lease);
        let prompt = after.pending_restore.expect("prompt kept after failure");
        assert_eq!(prompt.generation, pending_generation, "{point:?}");
        assert_eq!(prompt.total_restorable, 2, "{point:?}");
        let after_ids: Vec<String> = after.group.tabs.iter().map(|tab| tab.id.clone()).collect();
        assert_eq!(after_ids, before_ids, "{point:?}");
        assert!(
            after
                .group
                .tabs
                .iter()
                .any(|tab| tab.id == fresh_id && tab.phase == TabPhase::Ready),
            "{point:?}"
        );
        assert!(
            after
                .group
                .tabs
                .iter()
                .all(|tab| tab.id != one_id && tab.id != two_id),
            "{point:?}"
        );

        // SQLite still holds the original pending generation and the previous
        // complete working generation from before the restore attempt.
        assert_eq!(
            raw_pending(&h).map(|row| row.1),
            Some(pending_generation as i64),
            "{point:?}"
        );
        assert_eq!(
            raw_working(&h).map(|row| row.1),
            Some(working_generation),
            "{point:?}"
        );
        let mut inspect = HistoryStore::open(&h.paths).unwrap();
        let stored = inspect.load_pending().unwrap().unwrap().unwrap();
        assert_eq!(stored.generation, pending_generation, "{point:?}");
        let urls: Vec<&str> = stored
            .entries
            .iter()
            .filter_map(|e| e.url.as_deref())
            .collect();
        assert_eq!(
            urls,
            ["https://example.org/one", "https://example.org/two"],
            "{point:?}"
        );
        drop(inspect);

        // Retry: commit once, delete only the matching pending generation,
        // preserve the fresh page and load only the last active page.
        let restored = h.apply(
            "main",
            &lease,
            BrowserAction::SessionRestore {
                generation: Some(pending_generation),
            },
        );
        assert!(restored.accepted, "{point:?}");
        let value = restored.result.unwrap();
        assert_eq!(value["restored"], 2, "{point:?}");
        assert_eq!(value["activeTabId"], two_id.as_str(), "{point:?}");
        assert_eq!(restore_load_attempts(), 1, "{point:?}");
        assert_eq!(take_driver_loads(&h), [two_id.clone()], "{point:?}");
        let snapshot = h.snapshot("main", &lease);
        assert!(snapshot.pending_restore.is_none(), "{point:?}");
        let ids: Vec<&str> = snapshot
            .group
            .tabs
            .iter()
            .map(|tab| tab.id.as_str())
            .collect();
        assert_eq!(ids.len(), 3, "{point:?}");
        assert!(ids.contains(&fresh_id.as_str()), "{point:?}");
        assert!(ids.contains(&one_id.as_str()), "{point:?}");
        assert!(ids.contains(&two_id.as_str()), "{point:?}");
        let by_id = |id: &str| snapshot.group.tabs.iter().find(|tab| tab.id == id).unwrap();
        assert_eq!(by_id(&fresh_id).phase, TabPhase::Ready, "{point:?}");
        assert_eq!(by_id(&two_id).phase, TabPhase::Loading, "{point:?}");
        assert_eq!(by_id(&one_id).phase, TabPhase::Deferred, "{point:?}");
        assert_eq!(raw_pending(&h), None, "{point:?}");
        assert_eq!(
            raw_working(&h).map(|row| row.1),
            Some(working_generation + 1),
            "{point:?}"
        );

        // Reopen with a new service: the committed generation is readable and
        // every restored/fresh page appears exactly once.
        let mut h = h;
        h.restart();
        let mount = h.open_main();
        let lease = LeaseRef::from_mount(&mount);
        let snapshot = h.snapshot("main", &lease);
        let pending = snapshot
            .pending_restore
            .expect("restored generation recovers");
        let urls: Vec<&str> = pending
            .entries
            .iter()
            .filter_map(|e| e.url.as_deref())
            .collect();
        assert_eq!(
            urls,
            [
                "https://example.org/fresh",
                "https://example.org/one",
                "https://example.org/two"
            ],
            "{point:?}"
        );
        let mut unique = urls.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), urls.len(), "{point:?}");
        assert!(pending.total_restorable >= 3, "{point:?}");
    }
}

#[test]
fn stale_restore_defer_discard_do_not_consume_newer_generation_or_touch_live_pages() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    h.restart();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let old_generation = h
        .snapshot("main", &lease)
        .pending_restore
        .expect("old prompt")
        .generation;
    // A newer generation is stored while the in-memory prompt still holds the
    // old one (e.g. a late recovery or concurrent writer).
    let newer_generation = old_generation + 1;
    let newer = PendingData::new(
        newer_generation,
        vec![entry("newer-tab", "https://example.org/newer")],
        Some("newer-tab".into()),
    );
    HistoryStore::open(&h.paths)
        .unwrap()
        .save_pending(&newer)
        .unwrap();

    // A page opened by the user after that must stay unaffected by stale clicks.
    let fresh = h.open_url(&lease, "https://example.org/fresh", "Fresh");
    let working_before = raw_working(&h).expect("fresh working row");
    reset_restore_load_attempts();
    let _ = take_driver_loads(&h);

    let restore = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore {
            generation: Some(old_generation),
        },
    );
    let value = restore.result.unwrap();
    assert_eq!(value["stale"], true);
    assert_eq!(value["reason"], "generation");
    assert_eq!(restore_load_attempts(), 0);

    let defer = h.apply("main", &lease, BrowserAction::SessionDefer);
    let value = defer.result.unwrap();
    assert_eq!(value["deferred"], false);
    assert_eq!(value["stale"], true);

    let discard = h.apply("main", &lease, BrowserAction::SessionDiscard);
    let value = discard.result.unwrap();
    assert_eq!(value["discarded"], false);
    assert_eq!(value["stale"], true);

    // Memory still shows the old prompt untouched and the fresh page is Ready.
    let snapshot = h.snapshot("main", &lease);
    let memory_prompt = snapshot.pending_restore.expect("old prompt in memory");
    assert_eq!(memory_prompt.generation, old_generation);
    assert!(!memory_prompt.prompt_dismissed);
    assert!(
        snapshot
            .group
            .tabs
            .iter()
            .any(|tab| tab.id == fresh && tab.phase == TabPhase::Ready)
    );

    // SQLite still holds the newer pending generation and the fresh working row.
    assert_eq!(
        raw_pending(&h).map(|row| row.1),
        Some(newer_generation as i64)
    );
    assert_eq!(raw_working(&h), Some(working_before));
    assert!(take_driver_loads(&h).is_empty());
    let mut inspect = HistoryStore::open(&h.paths).unwrap();
    let stored = inspect.load_pending().unwrap().unwrap().unwrap();
    assert_eq!(stored.generation, newer_generation);
    assert_eq!(
        stored
            .entries
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["newer-tab"]
    );
    drop(inspect);

    // Reopen: the newer generation merged with the user's fresh page, once each.
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot
        .pending_restore
        .expect("newer generation survives stale clicks");
    let ids: Vec<&str> = pending.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"newer-tab"));
    assert_eq!(ids.iter().filter(|id| **id == fresh).count(), 1);
    let expected_generation = (working_before.1 as u64).max(newer_generation) + 1;
    assert_eq!(pending.generation, expected_generation);
}

#[test]
fn discard_faults_keep_prompt_and_rows_then_retry_deletes_and_keeps_fresh_pages() {
    for point in [FaultPoint::DiscardDeletePending, FaultPoint::DiscardCommit] {
        let mut h = Harness::new();
        let mount = h.open_main();
        let lease = LeaseRef::from_mount(&mount);
        h.open_url(&lease, "https://example.org/one", "One");
        h.exit_clean().unwrap();
        h.restart();

        let mount = h.open_main();
        let lease = LeaseRef::from_mount(&mount);
        let pending_generation = h
            .snapshot("main", &lease)
            .pending_restore
            .expect("prompt")
            .generation;
        let fresh = h.open_url(&lease, "https://example.org/fresh", "Fresh");
        let working_before = raw_working(&h).expect("fresh working row");
        let _ = take_driver_loads(&h);
        faults::clear();
        faults::fail_next(point);

        let error = h
            .apply_raw(
                "main",
                &lease,
                h.rev(),
                "discard-fault",
                BrowserAction::SessionDiscard,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        let snapshot = h.snapshot("main", &lease);
        assert_eq!(
            snapshot.pending_restore.as_ref().map(|p| p.generation),
            Some(pending_generation),
            "{point:?}"
        );
        assert!(
            snapshot
                .group
                .tabs
                .iter()
                .any(|tab| tab.id == fresh && tab.phase == TabPhase::Ready),
            "{point:?}"
        );
        assert_eq!(
            raw_pending(&h).map(|row| row.1),
            Some(pending_generation as i64),
            "{point:?}"
        );
        assert_eq!(raw_working(&h), Some(working_before), "{point:?}");
        assert!(take_driver_loads(&h).is_empty(), "{point:?}");

        // Retry: only the matching pending generation is deleted; live pages
        // and the working row are untouched.
        let discarded = h.apply("main", &lease, BrowserAction::SessionDiscard);
        assert_eq!(discarded.result.unwrap()["discarded"], true, "{point:?}");
        assert!(
            h.snapshot("main", &lease).pending_restore.is_none(),
            "{point:?}"
        );
        assert_eq!(raw_pending(&h), None, "{point:?}");
        assert_eq!(raw_working(&h), Some(working_before), "{point:?}");
        assert!(
            h.snapshot("main", &lease)
                .group
                .tabs
                .iter()
                .any(|tab| tab.id == fresh && tab.phase == TabPhase::Ready),
            "{point:?}"
        );

        // Close the user's page and exit cleanly: the discarded generation is
        // gone and must not prompt after restart.
        let _ = h.apply("main", &lease, BrowserAction::Close { tab_id: fresh });
        h.exit_clean().unwrap();
        h.restart();
        let mount = h.open_main();
        let lease = LeaseRef::from_mount(&mount);
        assert!(
            h.snapshot("main", &lease).pending_restore.is_none(),
            "{point:?}"
        );
    }
}

#[test]
fn abnormal_exit_and_normal_restart_recover_committed_generation_once() {
    // Abnormal exit: no clean-exit checkpoint flush, only the last autosaved
    // working generation remains.
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let first = h.open_url(&lease, "https://example.org/one", "One");
    let second = h.open_url(&lease, "https://example.org/two", "Two");
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: first.clone(),
        },
    );
    let working = raw_working(&h).expect("autosaved working row");
    assert!(!working.2, "autosave is not a clean exit");
    h.restart(); // process death without prepare_exit
    h.service.lock().session.load_schedule.test_loads.clear();

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot.pending_restore.expect("abnormal-exit prompt");
    let urls: Vec<&str> = pending
        .entries
        .iter()
        .filter_map(|e| e.url.as_deref())
        .collect();
    assert_eq!(urls, ["https://example.org/one", "https://example.org/two"]);
    assert_eq!(
        h.service
            .lock()
            .pending
            .as_ref()
            .and_then(|pending| pending.last_active_id.clone()),
        Some(first.clone())
    );
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);
    assert!(take_driver_loads(&h).is_empty());
    let _ = second;

    // Normal exit records cleanExit=true on the final generation and prompts too.
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/one", "One");
    h.exit_clean().unwrap();
    let working = raw_working(&h).expect("clean working row");
    assert!(working.2, "normal exit records cleanExit");
    h.restart();
    h.service.lock().session.load_schedule.test_loads.clear();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let pending = h
        .snapshot("main", &lease)
        .pending_restore
        .expect("normal-restart prompt");
    assert_eq!(pending.entries.len(), 1);
    assert_eq!(
        pending.entries[0].url.as_deref(),
        Some("https://example.org/one")
    );
    assert!(take_driver_loads(&h).is_empty());
}
