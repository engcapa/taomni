use super::*;
use crate::browser::history::HistoryStore;
use crate::browser::model::ErrorCode;
use crate::runtime::paths::ProfilePaths;

const NOW: u64 = 1_800_000_000_000;

mod conflict;
mod txn;

fn open(dir: &tempfile::TempDir) -> (ProfilePaths, HistoryStore) {
    let paths = ProfilePaths::isolated(dir.path());
    let store = HistoryStore::open(&paths).unwrap();
    (paths, store)
}

fn web(id: &str, url: &str, title: &str) -> CheckpointTab {
    CheckpointTab::Web {
        id: id.into(),
        url: url.into(),
        title: title.into(),
        pinned: false,
        zoom: 1.0,
    }
}

fn working(generation: u64, clean_exit: bool, groups: Vec<CheckpointGroup>) -> WorkingCheckpoint {
    WorkingCheckpoint {
        generation,
        clean_exit,
        last_group_id: groups.last().map(|group| group.id.clone()),
        active_tab_id: groups.last().and_then(|group| group.active_id.clone()),
        groups,
    }
}

#[test]
fn working_checkpoint_round_trips_groups_order_and_active_page() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    let groups = vec![
        CheckpointGroup {
            id: "grp-main".into(),
            active_id: Some("t1".into()),
            tabs: vec![
                web("t1", "https://example.org/one", "One"),
                web("t2", "https://example.org/two", "Two"),
            ],
        },
        CheckpointGroup {
            id: "grp-detached".into(),
            active_id: Some("t3".into()),
            tabs: vec![web("t3", "https://example.org/three", "Three")],
        },
    ];
    let outcome = store.save_working(&working(7, false, groups)).unwrap();
    assert_eq!(outcome, SaveWorkingOutcome::Saved);
    // Constructor layout is the frozen schema.
    let row: (i64, i64, i64, String) = store
        .conn
        .query_row(
            "SELECT schema, generation, clean_exit, payload_enc FROM checkpoints WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(row.0, 1);
    assert_eq!(row.1, 7);
    assert_eq!(row.2, 0);
    assert!(!row.3.contains("example.org"));
    let startup = store.load_startup(NOW).unwrap();
    let pending = startup.pending.unwrap();
    assert_eq!(pending.generation, 7);
    assert_eq!(pending.restorable_count(), 3);
    let urls: Vec<String> = pending
        .entries
        .iter()
        .map(|entry| entry.url.clone().unwrap_or_default())
        .collect();
    assert_eq!(
        urls,
        [
            "https://example.org/one",
            "https://example.org/two",
            "https://example.org/three"
        ]
    );
    // Global last active page is the active tab of the last group.
    assert_eq!(pending.last_active_id.as_deref(), Some("t3"));
    // Working row was consumed; a second startup does not duplicate it.
    let again = store.load_startup(NOW).unwrap();
    // Pending survives as the pending row (previous session's restore set).
    let pending_again = again.pending.unwrap();
    assert_eq!(pending_again.restorable_count(), 3);
}

#[test]
fn local_tabs_and_unrestorable_entries_are_kept_out_of_the_web_session() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("loc".into()),
        tabs: vec![
            web("w1", "https://example.org/", "Web"),
            CheckpointTab::Local {
                id: "loc".into(),
                path: "/tmp/report.html".into(),
                title: "Report".into(),
                pinned: true,
                zoom: 1.25,
                read_only_reason: None,
                source: "local".into(),
            },
            CheckpointTab::Unrestorable {
                id: "post".into(),
                kind: TabKind::Web,
                title: "Checkout".into(),
                reason: "method-post".into(),
                pinned: false,
                zoom: 1.0,
            },
        ],
    }];
    store.save_working(&working(2, false, groups)).unwrap();
    let startup = store.load_startup(NOW).unwrap();
    let pending = startup.pending.unwrap();
    assert_eq!(pending.entries.len(), 3);
    let local = pending
        .entries
        .iter()
        .find(|entry| entry.kind == TabKind::Local)
        .unwrap();
    assert_eq!(local.path.as_deref(), Some("/tmp/report.html"));
    assert_eq!(local.status, RestoreStatus::Restorable);
    assert_eq!(local.source.as_deref(), Some("local"));
    let post = pending
        .entries
        .iter()
        .find(|entry| entry.id == "post")
        .unwrap();
    assert_eq!(post.status, RestoreStatus::Unrestorable);
    assert_eq!(post.reason.as_deref(), Some("method-post"));
    assert!(post.url.is_none());
    // Order preserved: web, local, unrestorable.
    let ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, ["w1", "loc", "post"]);
    assert_eq!(pending.last_active_id.as_deref(), Some("loc"));
}

#[test]
fn restart_merges_previous_pending_with_new_working_by_id_and_target() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    // Run 1: pending set from an older session is deferred (kept).
    let old = PendingData::new(
        3,
        vec![
            RestoreEntry {
                id: "old1".into(),
                kind: TabKind::Web,
                title: "Old One".into(),
                url: Some("https://example.org/old".into()),
                path: None,
                pinned: false,
                zoom: 1.0,
                status: RestoreStatus::Restorable,
                reason: None,
                read_only_reason: None,
                source: None,
            },
            RestoreEntry {
                id: "dup-url".into(),
                kind: TabKind::Web,
                title: "Dup".into(),
                url: Some("https://example.org/new".into()),
                path: None,
                pinned: false,
                zoom: 1.0,
                status: RestoreStatus::Restorable,
                reason: None,
                read_only_reason: None,
                source: None,
            },
        ],
        Some("old1".into()),
    );
    store.save_pending(&old).unwrap();
    // Run 1 later writes a working set containing a page with the same URL.
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("new1".into()),
        tabs: vec![web("new1", "https://example.org/new", "New")],
    }];
    store.save_working(&working(5, true, groups)).unwrap();
    // Startup: fresh entries first, old entries kept except duplicate target/ids.
    let startup = store.load_startup(NOW).unwrap();
    let pending = startup.pending.unwrap();
    let ids: Vec<&str> = pending
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, ["new1", "old1"]);
    assert_eq!(pending.generation, 6);
    assert_eq!(pending.last_active_id.as_deref(), Some("new1"));
}

#[test]
fn normal_exit_writes_clean_exit_and_abnormal_exit_uses_last_generation() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("t1".into()),
        tabs: vec![web("t1", "https://example.org/one", "One")],
    }];
    store
        .save_working(&working(1, false, groups.clone()))
        .unwrap();
    let clean: i64 = store
        .conn
        .query_row(
            "SELECT clean_exit FROM checkpoints WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(clean, 0);
    // "Crash": no clean exit write. Startup still restores the latest valid one.
    let startup = store.load_startup(NOW).unwrap();
    assert_eq!(startup.pending.unwrap().entries.len(), 1);
    // Normal exit flips cleanExit on the final generation.
    let mut second = working(2, true, groups);
    second.active_tab_id = Some("t1".into());
    store.save_working(&second).unwrap();
    let clean: i64 = store
        .conn
        .query_row(
            "SELECT clean_exit FROM checkpoints WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(clean, 1);
}

#[test]
fn corrupted_working_record_is_isolated_while_pending_survives() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    let pending = PendingData::new(
        4,
        vec![RestoreEntry {
            id: "p1".into(),
            kind: TabKind::Web,
            title: "Pending".into(),
            url: Some("https://example.org/pending".into()),
            path: None,
            pinned: false,
            zoom: 1.0,
            status: RestoreStatus::Restorable,
            reason: None,
            read_only_reason: None,
            source: None,
        }],
        Some("p1".into()),
    );
    store.save_pending(&pending).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO checkpoints (id, schema, generation, clean_exit, payload_enc, extras_enc, degraded, updated_at)
             VALUES (1, 1, 9, 0, 'v1:%%%%', '', NULL, 0)",
            [],
        )
        .unwrap();
    let startup = store.load_startup(NOW).unwrap();
    assert_eq!(startup.pending.unwrap().entries.len(), 1);
    assert!(
        startup
            .notices
            .iter()
            .any(|notice| notice.detail_id.as_deref() == Some("checkpoint-corrupt"))
    );
    let isolated: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM corrupted_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(isolated >= 1);
}

#[test]
fn newer_schema_is_not_overwritten_or_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    store
        .conn
        .execute(
            "INSERT INTO checkpoints (id, schema, generation, clean_exit, payload_enc, extras_enc, degraded, updated_at)
             VALUES (1, 9, 9, 0, 'newer', '', NULL, 0)",
            [],
        )
        .unwrap();
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("t1".into()),
        tabs: vec![web("t1", "https://example.org/one", "One")],
    }];
    let outcome = store.save_working(&working(1, false, groups)).unwrap();
    assert_eq!(outcome, SaveWorkingOutcome::PreservedNewerSchema);
    let startup = store.load_startup(NOW).unwrap();
    assert!(startup.pending.is_none());
    let payload: String = store
        .conn
        .query_row(
            "SELECT payload_enc FROM checkpoints WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(payload, "newer");
}

#[test]
fn key_unavailable_blocks_sensitive_save_and_clean_exit_stays_degraded() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    // Break the key file: a short/invalid key makes decryption/encryption fail closed.
    std::fs::write(super::super::paths::key_path(&paths), b"short").unwrap();
    store.cipher = None;
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("t1".into()),
        tabs: vec![web("t1", "https://example.org/one", "One")],
    }];
    let error = store
        .save_working(&working(1, false, groups.clone()))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("key-unavailable"));
    // Clean exit cannot write plaintext; it records a degraded marker instead.
    let outcome = store.save_working(&working(2, true, groups)).unwrap();
    assert!(matches!(outcome, SaveWorkingOutcome::Degraded { .. }));
    let raw: String = store
        .conn
        .query_row(
            "SELECT payload_enc FROM checkpoints WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(raw.is_empty());
    let startup = store.load_startup(NOW).unwrap();
    assert!(startup.pending.is_none());
    assert!(
        startup
            .notices
            .iter()
            .any(|notice| notice.detail_id.as_deref() == Some("key-unavailable"))
    );
}

#[test]
fn restore_consumption_and_discard_clear_pending_without_touching_working() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut store) = open(&dir);
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("t1".into()),
        tabs: vec![web("t1", "https://example.org/one", "One")],
    }];
    store.save_working(&working(1, false, groups)).unwrap();
    let startup = store.load_startup(NOW).unwrap();
    let pending = startup.pending.unwrap();
    // Consuming (restore) clears the pending row.
    store.clear_pending().unwrap();
    assert!(store.load_pending().unwrap().is_none());
    let _ = pending;
    // A new working generation written after restore is independent.
    let groups = vec![CheckpointGroup {
        id: "grp".into(),
        active_id: Some("t2".into()),
        tabs: vec![web("t2", "https://example.org/two", "Two")],
    }];
    store.save_working(&working(3, false, groups)).unwrap();
    let next = store.load_startup(NOW).unwrap().pending.unwrap();
    assert_eq!(next.entries[0].id, "t2");
}

impl HistoryStore {
    /// Test hook: discard any cached cipher so a broken key file is re-read.
    #[cfg(test)]
    pub(crate) fn reset_cipher_for_tests(&mut self) {
        self.cipher = None;
    }
}
