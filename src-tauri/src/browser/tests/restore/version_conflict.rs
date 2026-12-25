//! S06 version-conflict restore test at the service/SQLite boundary.

use super::super::harness::{Harness, LeaseRef};
use super::txn::{RestoreSeed, raw_working, seed_restore_with_fresh_page, take_driver_loads};
use crate::browser::history::HistoryStore;
use crate::browser::model::*;
use crate::browser::paths;
use crate::browser::session_restore::{reset_restore_load_attempts, restore_load_attempts};
use rusqlite::{Connection, OptionalExtension};

fn raw_working_full(h: &Harness) -> Option<(i64, i64, bool, String, String, Option<String>)> {
    let conn = Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
    conn.query_row(
        "SELECT schema, generation, clean_exit, payload_enc, extras_enc, degraded
         FROM checkpoints WHERE id = 1",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, i64>(2)? != 0,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        },
    )
    .optional()
    .unwrap()
}

fn raw_pending_full(h: &Harness) -> Option<(i64, i64, String)> {
    let conn = Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
    conn.query_row(
        "SELECT schema, generation, payload_enc FROM pending_restore WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
    .unwrap()
}

#[test]
fn restore_version_conflict_keeps_prompt_pages_and_rows_then_retry_loads_active_once() {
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
    let pending_before = raw_pending_full(&h).expect("pending row before conflict");
    let working_before = raw_working_full(&h).expect("working row before conflict");
    assert_eq!(pending_before.1, pending_generation as i64);
    assert_eq!(working_before.1, working_generation);
    // Simulate a newer-version working checkpoint left by another build while
    // the readable pending generation is still offered for restore.
    {
        let conn = Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
        conn.execute(
            "UPDATE checkpoints SET schema = 9, payload_enc = 'newer-working', extras_enc = 'newer-extras'
             WHERE id = 1",
            [],
        )
        .unwrap();
    }
    reset_restore_load_attempts();
    let _ = take_driver_loads(&h);
    h.events();

    let conflict = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore {
            generation: Some(pending_generation),
        },
    );
    assert!(conflict.accepted, "conflict result: {conflict:?}");
    let value = conflict.result.unwrap();
    assert_eq!(value["restored"], 0);
    assert_eq!(value["retryable"], true);
    assert_eq!(value["versionConflict"], true);
    assert_eq!(value["reason"], "version-conflict");
    assert_eq!(value["detail"], "checkpoint-schema");
    assert_eq!(value["generation"], pending_generation);
    // No native load was scheduled on the blocked restore.
    assert_eq!(restore_load_attempts(), 0);
    assert!(take_driver_loads(&h).is_empty());

    // The prompt, live pages and selection are untouched.
    let after = h.snapshot("main", &lease);
    let prompt = after
        .pending_restore
        .expect("prompt kept after version conflict");
    assert_eq!(prompt.generation, pending_generation);
    assert_eq!(prompt.total_restorable, 2);
    assert!(!prompt.prompt_dismissed);
    let after_ids: Vec<String> = after.group.tabs.iter().map(|tab| tab.id.clone()).collect();
    assert_eq!(after_ids, before_ids);
    assert_eq!(after.group.active_tab_id, before.group.active_tab_id);
    assert!(
        after
            .group
            .tabs
            .iter()
            .any(|tab| tab.id == fresh_id && tab.phase == TabPhase::Ready),
        "fresh page stays live"
    );
    assert!(
        after
            .group
            .tabs
            .iter()
            .all(|tab| tab.id != one_id && tab.id != two_id)
    );
    // A retryable storage notice explains why restore was postponed.
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("retryable conflict notice");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "STORAGE_FAILED");
    assert_eq!(notice.payload["delta"]["detailId"], "checkpoint-schema");
    assert_eq!(notice.payload["delta"]["action"], "retry");

    // Reopen SQLite while the service is idle: both rows and all ciphertext are
    // intact, and the pending generation is still readable.
    assert_eq!(raw_pending_full(&h), Some(pending_before.clone()));
    assert_eq!(
        raw_working_full(&h),
        Some((
            9,
            working_generation,
            false,
            "newer-working".into(),
            "newer-extras".into(),
            None
        ))
    );
    let mut inspect = HistoryStore::open(&h.paths).unwrap();
    let stored = inspect.load_pending().unwrap().unwrap().unwrap();
    assert_eq!(stored.generation, pending_generation);
    let urls: Vec<&str> = stored
        .entries
        .iter()
        .filter_map(|e| e.url.as_deref())
        .collect();
    assert_eq!(urls, ["https://example.org/one", "https://example.org/two"]);
    drop(inspect);

    // Normal state returns (the working row is readable again): retry commits,
    // consumes only the matching pending generation and loads the active page
    // exactly once.
    {
        let conn = Connection::open(paths::browsing_db_path(&h.paths)).unwrap();
        conn.execute(
            "UPDATE checkpoints SET schema = ?1, generation = ?2, clean_exit = ?3,
                    payload_enc = ?4, extras_enc = ?5, degraded = ?6 WHERE id = 1",
            rusqlite::params![
                working_before.0,
                working_before.1,
                working_before.2 as i64,
                working_before.3,
                working_before.4,
                working_before.5,
            ],
        )
        .unwrap();
    }
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore {
            generation: Some(pending_generation),
        },
    );
    assert!(restored.accepted);
    let value = restored.result.unwrap();
    assert_eq!(value["restored"], 2);
    assert_eq!(value["activeTabId"], two_id.as_str());
    assert_eq!(restore_load_attempts(), 1);
    assert_eq!(take_driver_loads(&h), [two_id.clone()]);
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.pending_restore.is_none());
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.contains(&fresh_id.as_str()));
    assert!(ids.contains(&one_id.as_str()));
    assert!(ids.contains(&two_id.as_str()));
    let by_id = |id: &str| snapshot.group.tabs.iter().find(|tab| tab.id == id).unwrap();
    assert_eq!(by_id(&fresh_id).phase, TabPhase::Ready);
    assert_eq!(by_id(&two_id).phase, TabPhase::Loading);
    assert_eq!(by_id(&one_id).phase, TabPhase::Deferred);
    assert!(raw_pending_full(&h).is_none());
    assert_eq!(
        raw_working(&h).map(|row| row.1),
        Some(working_generation + 1)
    );

    // Reopen with a new service: the committed generation recovers every page
    // exactly once.
    let mut h = h;
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let snapshot = h.snapshot("main", &lease);
    let pending = snapshot
        .pending_restore
        .expect("restored generation recovers after retry");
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
        ]
    );
    let mut unique = urls.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), urls.len());
}
