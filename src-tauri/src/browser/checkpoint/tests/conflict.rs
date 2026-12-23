//! S06 conflict-preservation unit tests (unconsumed working generation).

use super::{open, web, working};
use crate::browser::checkpoint::{PendingData, RestoreCommitOutcome};
use crate::browser::history::HistoryStore;
use crate::browser::model::{RestoreEntry, RestoreStatus, TabKind};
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

fn pending_data(generation: u64, entries: Vec<RestoreEntry>, last: Option<&str>) -> PendingData {
    PendingData::new(generation, entries, last.map(str::to_string))
}

fn group(
    active: &str,
    tabs: &[(&str, &str, &str)],
) -> Vec<crate::browser::checkpoint::CheckpointGroup> {
    vec![crate::browser::checkpoint::CheckpointGroup {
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

#[test]
fn restore_commit_unconsumed_working_generation_is_retryable_and_preserves_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut store) = open(&dir);
    store
        .save_working(&working(
            5,
            false,
            group("old", &[("old", "https://example.org/old", "Old")]),
        ))
        .unwrap();
    store
        .save_pending(&pending_data(
            4,
            vec![
                restorable("a", "https://example.org/a"),
                restorable("b", "https://example.org/b"),
            ],
            Some("a"),
        ))
        .unwrap();
    let raw_working_before = {
        let (schema, generation, payload, extras): (i64, i64, String, String) = store
            .conn
            .query_row(
                "SELECT schema, generation, payload_enc, extras_enc FROM checkpoints WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        (schema, generation, payload, extras)
    };
    let raw_pending_before = raw_pending(&store).expect("pending before conflict");
    // Generation 7 would skip the unconsumed complete generation 5.
    let next = working(7, false, group("a", &[("a", "https://example.org/a", "A")]));
    let outcome = store.commit_restore(&next, 4).unwrap();
    assert_eq!(
        outcome,
        RestoreCommitOutcome::Retryable {
            reason: "checkpoint-unconsumed"
        }
    );
    // Both rows and all ciphertext remain untouched and readable.
    assert_eq!(raw_pending(&store), Some(raw_pending_before));
    assert_eq!(pending_ids(&mut store), ["a", "b"]);
    let raw_working_after: (i64, i64, String, String) = store
        .conn
        .query_row(
            "SELECT schema, generation, payload_enc, extras_enc FROM checkpoints WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(raw_working_after, raw_working_before);
    assert_eq!(raw_working_after.1, 5);
    drop(store);

    // Reopen and normalize the working row (remove the unconsumed gap): the
    // same restore then commits and consumes only the matching generation.
    let mut reopened = HistoryStore::open(&paths).unwrap();
    reopened
        .conn
        .execute("DELETE FROM checkpoints WHERE id = 1", [])
        .unwrap();
    let outcome = reopened.commit_restore(&next, 4).unwrap();
    assert_eq!(outcome, RestoreCommitOutcome::Committed);
    assert_eq!(raw_working(&reopened).unwrap().1, 7);
    assert!(raw_pending(&reopened).is_none());
}
