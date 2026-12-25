use super::{NOW, open, web, working};
use crate::browser::checkpoint::faults::{self, FaultPoint};
use crate::browser::checkpoint::{
    CheckpointGroup, PendingData, PendingDeleteOutcome, RestoreCommitOutcome,
};
use crate::browser::history::HistoryStore;
use crate::browser::model::{ErrorCode, RestoreEntry, RestoreStatus, TabKind};
use crate::browser::paths;
use crate::runtime::paths::ProfilePaths;
use rusqlite::OptionalExtension;

fn restorable(id: &str, url: &str) -> RestoreEntry {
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

fn unrestorable(id: &str, reason: &str) -> RestoreEntry {
    RestoreEntry {
        id: id.into(),
        kind: TabKind::Web,
        title: id.into(),
        url: None,
        path: None,
        pinned: false,
        zoom: 1.0,
        status: RestoreStatus::Unrestorable,
        reason: Some(reason.into()),
        read_only_reason: None,
        source: None,
    }
}

fn pending_data(generation: u64, entries: Vec<RestoreEntry>, last: Option<&str>) -> PendingData {
    PendingData::new(generation, entries, last.map(str::to_string))
}

fn group(active: &str, tabs: &[(&str, &str, &str)]) -> Vec<CheckpointGroup> {
    vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some(active.into()),
        tabs: tabs
            .iter()
            .map(|(id, url, title)| web(id, url, title))
            .collect(),
    }]
}

fn raw_working(store: &HistoryStore) -> Option<(i64, i64, bool, Option<String>)> {
    store
        .conn
        .query_row(
            "SELECT schema, generation, clean_exit, degraded FROM checkpoints WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get(3)?,
                ))
            },
        )
        .optional()
        .unwrap()
}

fn raw_pending(store: &HistoryStore) -> Option<(i64, i64, String)> {
    store
        .conn
        .query_row(
            "SELECT schema, generation, payload_enc FROM pending_restore WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .unwrap()
}

fn pending_ids(store: &mut HistoryStore) -> Vec<String> {
    store
        .load_pending()
        .unwrap()
        .unwrap()
        .unwrap()
        .entries
        .into_iter()
        .map(|entry| entry.id)
        .collect()
}

fn seed_pending_and_working(dir: &tempfile::TempDir) -> ProfilePaths {
    let (paths, mut store) = open(dir);
    let old = pending_data(
        4,
        vec![
            restorable("old1", "https://example.org/old"),
            restorable("shared", "https://example.org/shared"),
        ],
        Some("old1"),
    );
    store.save_pending(&old).unwrap();
    let groups = group(
        "new1",
        &[
            ("new1", "https://example.org/new", "New"),
            ("dup", "https://example.org/shared", "Shared"),
        ],
    );
    store.save_working(&working(7, false, groups)).unwrap();
    drop(store);
    paths
}

#[test]
fn startup_migration_failure_at_write_delete_or_commit_keeps_old_rows_and_retries() {
    for point in [
        FaultPoint::StartupWritePending,
        FaultPoint::StartupDeleteWorking,
        FaultPoint::StartupCommit,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let paths = seed_pending_and_working(&dir);
        let mut store = HistoryStore::open(&paths).unwrap();
        faults::clear();
        faults::fail_next(point);
        let error = store.load_startup(NOW).unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        assert_eq!(
            error.detail_id.as_deref(),
            Some("checkpoint-write"),
            "{point:?}"
        );
        drop(store);

        // Reopen with a fresh store: both previous rows must be intact.
        let mut reopened = HistoryStore::open(&paths).unwrap();
        let (schema, generation, _, degraded) =
            raw_working(&reopened).expect("old working row kept");
        assert_eq!((schema, generation, degraded), (1, 7, None), "{point:?}");
        let (pending_schema, pending_generation, _) =
            raw_pending(&reopened).expect("old pending row kept");
        assert_eq!((pending_schema, pending_generation), (1, 4), "{point:?}");
        assert_eq!(
            pending_ids(&mut reopened),
            ["old1", "shared"],
            "{point:?}: old pending readable before retry"
        );

        // Retry after reopening: migration commits, dedupes by target and keeps
        // exactly one generation readable.
        let startup = reopened.load_startup(NOW).unwrap();
        let pending = startup.pending.expect("prompt after retry");
        let ids: Vec<&str> = pending
            .entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(ids, ["new1", "dup", "old1"], "{point:?}");
        assert_eq!(pending.generation, 8, "{point:?}");
        assert_eq!(pending.last_active_id.as_deref(), Some("new1"), "{point:?}");
        assert_eq!(startup.working_generation, 9, "{point:?}");
        assert!(raw_working(&reopened).is_none(), "{point:?}");
        drop(reopened);

        let mut final_store = HistoryStore::open(&paths).unwrap();
        let (_, stored_generation, _) = raw_pending(&final_store).expect("merged pending stored");
        assert_eq!(stored_generation, 8, "{point:?}");
        assert_eq!(
            pending_ids(&mut final_store),
            ["new1", "dup", "old1"],
            "{point:?}"
        );
        // A second open after the committed migration sees the same set once.
        let again = final_store.load_startup(NOW).unwrap();
        let again_ids: Vec<String> = again
            .pending
            .unwrap()
            .entries
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(again_ids, ["new1", "dup", "old1"], "{point:?}");
    }
}

#[test]
fn startup_clear_pending_failure_keeps_row_and_retries() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    let only_unrestorable =
        pending_data(4, vec![unrestorable("post", "method-post")], Some("post"));
    store.save_pending(&only_unrestorable).unwrap();
    drop(store);

    let mut store = HistoryStore::open(&paths).unwrap();
    faults::clear();
    faults::fail_next(FaultPoint::StartupDeletePending);
    let error = store.load_startup(NOW).unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("checkpoint-clear"));
    assert!(
        raw_pending(&store).is_some(),
        "pending row kept after failed clear"
    );

    let startup = store.load_startup(NOW).unwrap();
    assert!(startup.pending.is_none());
    assert!(raw_pending(&store).is_none());
}

#[test]
fn newer_schema_pending_is_preserved_and_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    store
        .save_working(&working(
            7,
            false,
            group("t1", &[("t1", "https://example.org/one", "One")]),
        ))
        .unwrap();
    store
        .conn
        .execute(
            "INSERT OR REPLACE INTO pending_restore (id, schema, generation, payload_enc, updated_at)
             VALUES (1, 9, 4, 'newer-pending', 0)",
            [],
        )
        .unwrap();
    drop(store);

    let mut store = HistoryStore::open(&paths).unwrap();
    let error = store
        .save_pending(&pending_data(
            5,
            vec![restorable("x", "https://example.org/x")],
            None,
        ))
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("checkpoint-schema"));
    assert_eq!(
        raw_pending(&store).map(|(schema, _, payload)| (schema, payload)),
        Some((9, "newer-pending".into()))
    );

    let startup = store.load_startup(NOW).unwrap();
    assert!(startup.pending.is_none());
    assert!(
        startup
            .notices
            .iter()
            .any(|notice| notice.detail_id.as_deref() == Some("checkpoint-schema"))
    );
    // Both the newer pending row and our working row stay untouched for a
    // newer-version run or a later repair.
    assert_eq!(
        raw_pending(&store).map(|(schema, generation, payload)| (schema, generation, payload)),
        Some((9, 4, "newer-pending".into()))
    );
    let (_, generation, _, _) = raw_working(&store).expect("working row kept");
    assert_eq!(generation, 7);
}

#[test]
fn key_blocked_startup_preserves_working_and_later_save_folds_it_into_pending() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    store
        .save_working(&working(
            5,
            false,
            group("old1", &[("old1", "https://example.org/old", "Old")]),
        ))
        .unwrap();
    let key_path = paths::key_path(&paths);
    let key_bytes = std::fs::read(&key_path).unwrap();
    std::fs::write(&key_path, b"short").unwrap();
    drop(store);

    // Startup with an unreadable key keeps the encrypted working row.
    let mut blocked = HistoryStore::open(&paths).unwrap();
    let startup = blocked.load_startup(NOW).unwrap();
    assert!(startup.pending.is_none());
    assert!(
        startup
            .notices
            .iter()
            .any(|notice| notice.detail_id.as_deref() == Some("key-unavailable"))
    );
    let (_, generation, _, _) = raw_working(&blocked).expect("working preserved");
    assert_eq!(generation, 5);

    // A later save while the key is still unavailable must not overwrite it.
    let error = blocked
        .save_working(&working(
            7,
            false,
            group("fresh", &[("fresh", "https://example.org/fresh", "Fresh")]),
        ))
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("key-unavailable"));
    assert_eq!(raw_working(&blocked).unwrap().1, 5);
    drop(blocked);

    // Once the key is readable again, the next save preserves the unconsumed
    // complete generation as pending instead of overwriting it.
    std::fs::write(&key_path, &key_bytes).unwrap();
    let mut healed = HistoryStore::open(&paths).unwrap();
    healed
        .save_working(&working(
            7,
            false,
            group("fresh", &[("fresh", "https://example.org/fresh", "Fresh")]),
        ))
        .unwrap();
    assert_eq!(
        pending_ids(&mut healed),
        ["old1"],
        "old working folded into pending"
    );
    assert_eq!(raw_working(&healed).unwrap().1, 7);
    drop(healed);

    let mut reopened = HistoryStore::open(&paths).unwrap();
    let startup = reopened.load_startup(NOW).unwrap();
    let pending = startup
        .pending
        .expect("old and fresh pages remain restorable");
    let ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, ["fresh", "old1"]);
}

#[test]
fn restore_commit_failure_at_write_delete_or_commit_rolls_back_and_retries() {
    for point in [
        FaultPoint::RestoreWriteWorking,
        FaultPoint::RestoreDeletePending,
        FaultPoint::RestoreCommit,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (paths, mut store) = open(&dir);
        // Existing sequential working row (fresh page C) + pending restore A/B.
        store
            .save_working(&working(
                5,
                false,
                group("fresh", &[("fresh", "https://example.org/fresh", "Fresh")]),
            ))
            .unwrap();
        store
            .save_pending(&pending_data(
                4,
                vec![
                    restorable("a", "https://example.org/a"),
                    restorable("b", "https://example.org/b"),
                ],
                Some("b"),
            ))
            .unwrap();

        let next = working(
            6,
            false,
            group(
                "b",
                &[
                    ("a", "https://example.org/a", "A"),
                    ("b", "https://example.org/b", "B"),
                ],
            ),
        );
        faults::clear();
        faults::fail_next(point);
        let error = store.commit_restore(&next, 4).unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        drop(store);

        // Reopen: old working generation and old pending generation are intact.
        let mut reopened = HistoryStore::open(&paths).unwrap();
        assert_eq!(raw_working(&reopened).unwrap().1, 5, "{point:?}");
        let (_, pending_generation, _) = raw_pending(&reopened).expect("pending kept");
        assert_eq!(pending_generation, 4, "{point:?}");
        assert_eq!(pending_ids(&mut reopened), ["a", "b"], "{point:?}");

        // Retry commits working + pending delete atomically.
        let outcome = reopened.commit_restore(&next, 4).unwrap();
        assert_eq!(outcome, RestoreCommitOutcome::Committed);
        assert!(raw_pending(&reopened).is_none(), "{point:?}");
        assert_eq!(raw_working(&reopened).unwrap().1, 6, "{point:?}");
        drop(reopened);

        // Reopen and consume the written working generation; each tab once.
        let mut final_store = HistoryStore::open(&paths).unwrap();
        let startup = final_store.load_startup(NOW).unwrap();
        let pending = startup.pending.expect("restored generation readable");
        let ids: Vec<&str> = pending
            .entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(ids, ["a", "b"], "{point:?}");
    }
}

#[test]
fn restore_commit_rejects_stale_or_newer_pending_and_preserves_newer_working() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    store
        .save_working(&working(
            5,
            false,
            group("fresh", &[("fresh", "https://example.org/fresh", "Fresh")]),
        ))
        .unwrap();
    store
        .save_pending(&pending_data(
            4,
            vec![restorable("a", "https://example.org/a")],
            Some("a"),
        ))
        .unwrap();
    let next = working(6, false, group("a", &[("a", "https://example.org/a", "A")]));

    // Wrong generation: stale no-op, nothing changes.
    let stale = store.commit_restore(&next, 3).unwrap();
    assert_eq!(stale, RestoreCommitOutcome::StalePending);
    assert_eq!(raw_working(&store).unwrap().1, 5);
    assert_eq!(raw_pending(&store).map(|row| row.1), Some(4));

    // A newer-schema pending row must never be consumed by this version.
    store
        .conn
        .execute(
            "UPDATE pending_restore SET schema = 9, payload_enc = 'newer-pending' WHERE id = 1",
            [],
        )
        .unwrap();
    let stale = store.commit_restore(&next, 4).unwrap();
    assert_eq!(stale, RestoreCommitOutcome::StalePending);
    assert_eq!(raw_working(&store).unwrap().1, 5);
    assert_eq!(
        raw_pending(&store).map(|(schema, _, payload)| (schema, payload)),
        Some((9, "newer-pending".into()))
    );

    // A newer-schema working row cannot be safely replaced: the conflict is
    // retryable, both rows and the readable pending ciphertext are preserved,
    // and nothing is consumed.
    store
        .conn
        .execute("DELETE FROM pending_restore WHERE id = 1", [])
        .unwrap();
    store
        .save_pending(&pending_data(
            4,
            vec![restorable("a", "https://example.org/a")],
            Some("a"),
        ))
        .unwrap();
    let (_, _, _, original_extras): (i64, i64, String, String) = store
        .conn
        .query_row(
            "SELECT schema, generation, payload_enc, extras_enc FROM checkpoints WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE checkpoints SET schema = 9, payload_enc = 'newer-working' WHERE id = 1",
            [],
        )
        .unwrap();
    let pending_before = raw_pending(&store).expect("pending row before conflict");
    let outcome = store.commit_restore(&next, 4).unwrap();
    assert_eq!(
        outcome,
        RestoreCommitOutcome::Retryable {
            reason: "checkpoint-schema"
        }
    );
    assert_eq!(raw_pending(&store), Some(pending_before));
    assert_eq!(
        pending_ids(&mut store),
        ["a"],
        "readable pending record stays intact"
    );
    assert_eq!(
        raw_working(&store).map(|(schema, generation, _, _)| (schema, generation)),
        Some((9, 5))
    );
    let (_, _, payload_enc, extras_enc) = store
        .conn
        .query_row(
            "SELECT schema, generation, payload_enc, extras_enc FROM checkpoints WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        (payload_enc.as_str(), extras_enc.as_str()),
        ("newer-working", original_extras.as_str())
    );
    // Once the working row is normal again the same restore commits and consumes
    // exactly the pending generation it wrote.
    store
        .conn
        .execute(
            "UPDATE checkpoints SET schema = 1, payload_enc = '', extras_enc = '' WHERE id = 1",
            [],
        )
        .unwrap();
    assert_eq!(
        store.commit_restore(&next, 4).unwrap(),
        RestoreCommitOutcome::Committed
    );
    assert!(raw_pending(&store).is_none());
    assert_eq!(raw_working(&store).unwrap().1, 6);
}

#[test]
fn restore_commit_key_unavailable_preserves_pending_and_old_working() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    store
        .save_working(&working(
            5,
            false,
            group("fresh", &[("fresh", "https://example.org/fresh", "Fresh")]),
        ))
        .unwrap();
    store
        .save_pending(&pending_data(
            4,
            vec![restorable("a", "https://example.org/a")],
            Some("a"),
        ))
        .unwrap();
    let key_path = paths::key_path(&paths);
    let key_bytes = std::fs::read(&key_path).unwrap();
    std::fs::write(&key_path, b"short").unwrap();
    drop(store);

    let mut blocked = HistoryStore::open(&paths).unwrap();
    let next = working(6, false, group("a", &[("a", "https://example.org/a", "A")]));
    let outcome = blocked.commit_restore(&next, 4).unwrap();
    assert_eq!(
        outcome,
        RestoreCommitOutcome::Retryable {
            reason: "key-unavailable"
        }
    );
    assert_eq!(raw_working(&blocked).unwrap().1, 5);
    assert_eq!(raw_pending(&blocked).map(|row| row.1), Some(4));

    // Repairing the key lets the same restore commit without losing anything.
    std::fs::write(&key_path, &key_bytes).unwrap();
    drop(blocked);
    let mut healed = HistoryStore::open(&paths).unwrap();
    let outcome = healed.commit_restore(&next, 4).unwrap();
    assert_eq!(outcome, RestoreCommitOutcome::Committed);
    assert_eq!(raw_working(&healed).unwrap().1, 6);
    assert!(raw_pending(&healed).is_none());
}

#[test]
fn discard_delete_failure_at_delete_or_commit_rolls_back_and_retries() {
    for point in [FaultPoint::DiscardDeletePending, FaultPoint::DiscardCommit] {
        let dir = tempfile::tempdir().unwrap();
        let (paths, mut store) = open(&dir);
        store
            .save_pending(&pending_data(
                4,
                vec![restorable("a", "https://example.org/a")],
                Some("a"),
            ))
            .unwrap();
        faults::clear();
        faults::fail_next(point);
        let error = store.delete_pending_generation(4).unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        drop(store);

        let mut reopened = HistoryStore::open(&paths).unwrap();
        assert_eq!(
            raw_pending(&reopened).map(|row| row.1),
            Some(4),
            "{point:?}"
        );
        let outcome = reopened.delete_pending_generation(4).unwrap();
        assert_eq!(outcome, PendingDeleteOutcome::Deleted, "{point:?}");
        assert!(raw_pending(&reopened).is_none(), "{point:?}");
    }
}

#[test]
fn discard_rejects_mismatched_generation_and_newer_schema() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    store
        .save_pending(&pending_data(
            4,
            vec![restorable("a", "https://example.org/a")],
            Some("a"),
        ))
        .unwrap();
    assert_eq!(
        store.delete_pending_generation(3).unwrap(),
        PendingDeleteOutcome::Stale
    );
    assert_eq!(raw_pending(&store).map(|row| row.1), Some(4));

    store
        .conn
        .execute(
            "UPDATE pending_restore SET schema = 9, payload_enc = 'newer-pending' WHERE id = 1",
            [],
        )
        .unwrap();
    assert_eq!(
        store.delete_pending_generation(4).unwrap(),
        PendingDeleteOutcome::Stale
    );
    assert_eq!(
        raw_pending(&store).map(|(schema, _, payload)| (schema, payload)),
        Some((9, "newer-pending".into()))
    );
}

#[test]
fn abnormal_exit_and_normal_restart_keep_each_committed_generation_readable() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut first) = open(&dir);
    // Run 1: abnormal exit (clean_exit=false), no clean checkpoint flush.
    first
        .save_working(&working(
            5,
            false,
            group(
                "a",
                &[
                    ("a", "https://example.org/a", "A"),
                    ("b", "https://example.org/b", "B"),
                ],
            ),
        ))
        .unwrap();
    assert!(!raw_working(&first).unwrap().2);
    drop(first);

    // Reopen: latest committed generation is consumed into pending once.
    let mut second = HistoryStore::open(&paths).unwrap();
    let startup = second.load_startup(NOW).unwrap();
    let pending = startup.pending.expect("abnormal-exit generation recovered");
    assert_eq!(startup.working_generation, 6);
    let ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, ["a", "b"]);

    // Run 2: normal exit (clean_exit=true) with a new working generation.
    second
        .save_working(&working(
            7,
            true,
            group(
                "b",
                &[
                    ("b", "https://example.org/b", "B"),
                    ("c", "https://example.org/c", "C"),
                ],
            ),
        ))
        .unwrap();
    assert!(raw_working(&second).unwrap().2);
    drop(second);

    // Reopen: normal-exit generation merges with the deferred pending set,
    // deduping b and keeping each page exactly once.
    let mut third = HistoryStore::open(&paths).unwrap();
    let startup = third.load_startup(NOW).unwrap();
    let pending = startup.pending.expect("merged pending");
    let ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, ["b", "c", "a"]);
    let again = third.load_startup(NOW).unwrap();
    let again_ids: Vec<String> = again
        .pending
        .unwrap()
        .entries
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(again_ids, ["b", "c", "a"]);
}

#[test]
fn save_working_failure_while_preserving_unconsumed_generation_rolls_back_and_retries() {
    for point in [
        FaultPoint::SaveWritePending,
        FaultPoint::SaveWriteWorking,
        FaultPoint::SaveCommit,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (paths, mut store) = open(&dir);
        store
            .save_working(&working(
                5,
                false,
                group("old", &[("old", "https://example.org/old", "Old")]),
            ))
            .unwrap();
        // Generation gap: generation 7 arrives while generation 5 was never
        // consumed (for example after a key-blocked startup).
        let next = working(
            7,
            false,
            group("new", &[("new", "https://example.org/new", "New")]),
        );
        faults::clear();
        faults::fail_next(point);
        let error = store.save_working(&next).unwrap_err();
        assert_eq!(error.code, ErrorCode::StorageFailed, "{point:?}");
        // The old complete working row stays intact and no half-written
        // pending row appears when any phase fails.
        assert_eq!(raw_working(&store).unwrap().1, 5, "{point:?}");
        assert!(raw_pending(&store).is_none(), "{point:?}");
        drop(store);

        let mut reopened = HistoryStore::open(&paths).unwrap();
        reopened.save_working(&next).unwrap();
        assert_eq!(raw_working(&reopened).unwrap().1, 7, "{point:?}");
        assert_eq!(pending_ids(&mut reopened), ["old"], "{point:?}");
        drop(reopened);

        let mut final_store = HistoryStore::open(&paths).unwrap();
        let startup = final_store.load_startup(NOW).unwrap();
        let ids: Vec<String> = startup
            .pending
            .unwrap()
            .entries
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids, ["new", "old"], "{point:?}");
    }
}
