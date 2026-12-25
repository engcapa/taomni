use super::*;
use crate::browser::model::{ErrorCode, RestoreEntry};

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;
const NOW: u64 = 1_800_000_000_000;

fn store(dir: &tempfile::TempDir) -> (ProfilePaths, HistoryStore) {
    let paths = ProfilePaths::isolated(dir.path());
    let store = HistoryStore::open(&paths).unwrap();
    (paths, store)
}

#[test]
fn recorded_history_is_encrypted_and_filtered_by_retention() {
    let dir = tempfile::tempdir().unwrap();
    let (paths, mut history) = store(&dir);
    let generation = history.history_generation().unwrap();
    let old = NOW - (30 * DAY) - 1;
    history
        .add_visit("https://old.example/page", "Old", old, generation)
        .unwrap();
    history
        .add_visit(
            "https://example.org/a?q=1",
            "Example A",
            NOW - HOUR,
            generation,
        )
        .unwrap();
    history
        .add_visit("https://other.example/b", "Other B", NOW, generation)
        .unwrap();
    // Raw storage never contains the URL or title in clear.
    let stored = history.raw_encrypted_urls();
    assert!(
        stored
            .iter()
            .all(|raw| !raw.contains("example") && raw.starts_with("v1:"))
    );
    let page = history
        .read_history(None, Some(10), None, None, NOW)
        .unwrap();
    assert_eq!(page.total, Some(2));
    assert_eq!(page.entries[0].url, "https://other.example/b");
    assert_eq!(page.entries[1].url, "https://example.org/a?q=1");
    // 30-day boundary: exactly 30 days old is kept, one ms older is pruned.
    let boundary = NOW - 30 * DAY;
    history
        .add_visit(
            "https://boundary.example/",
            "Boundary",
            boundary,
            generation,
        )
        .unwrap();
    let page = history
        .read_history(None, Some(10), None, None, NOW)
        .unwrap();
    assert!(
        page.entries
            .iter()
            .any(|entry| entry.url == "https://boundary.example/")
    );
    // Cross-day pruning removes the boundary entry once a day passes.
    let later = NOW + DAY;
    history.maybe_prune_on_day_change(later).unwrap();
    let page = history
        .read_history(None, Some(10), None, None, later)
        .unwrap();
    // The 30-day-old boundary entry is pruned; recent entries are kept.
    assert_eq!(page.total, Some(2));
    assert!(
        page.entries
            .iter()
            .all(|entry| entry.url != "https://boundary.example/")
    );
    assert!(
        page.entries
            .iter()
            .any(|entry| entry.url == "https://example.org/a?q=1")
    );
    let _ = paths;
}

#[test]
fn history_filters_by_query_site_and_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut history) = store(&dir);
    let generation = history.history_generation().unwrap();
    for (index, (url, title)) in [
        ("https://docs.example.org/rust", "Rust Guide"),
        ("https://news.example.org/world", "World News"),
        ("https://docs.example.org/tokio", "Tokio Runtime"),
        ("https://other.test/rust", "Rust at other"),
    ]
    .iter()
    .enumerate()
    {
        history
            .add_visit(url, title, NOW - (index as u64) * 1000, generation)
            .unwrap();
    }
    let rust = history
        .read_history(None, Some(10), Some("rust"), None, NOW)
        .unwrap();
    assert_eq!(rust.total, Some(2));
    assert_eq!(rust.entries.len(), 2);
    let docs = history
        .read_history(None, Some(10), None, Some("docs.example.org"), NOW)
        .unwrap();
    assert_eq!(docs.total, Some(2));
    // Site may also be supplied as a full URL.
    let by_url = history
        .read_history(
            None,
            Some(10),
            None,
            Some("https://docs.example.org/x"),
            NOW,
        )
        .unwrap();
    assert_eq!(by_url.total, Some(2));
    // Pagination walks the full set without repeats or gaps.
    let first = history
        .read_history(None, Some(2), None, None, NOW)
        .unwrap();
    assert_eq!(first.entries.len(), 2);
    assert!(first.next_cursor.is_some());
    let second = history
        .read_history(first.next_cursor.as_deref(), Some(2), None, None, NOW)
        .unwrap();
    assert_eq!(second.entries.len(), 2);
    assert!(second.next_cursor.is_none());
    let mut seen: Vec<String> = first
        .entries
        .iter()
        .chain(second.entries.iter())
        .map(|entry| entry.url.clone())
        .collect();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 4);
}

#[test]
fn clearing_history_keeps_bookmarks_and_restore_and_blocks_late_visits() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut history) = store(&dir);
    let generation = history.history_generation().unwrap();
    history
        .add_visit("https://example.org/1", "One", NOW, generation)
        .unwrap();
    history
        .record_closed("https://example.org/closed", "Closed", false, 1.0, NOW)
        .unwrap();
    let pending = super::super::checkpoint::PendingData::new(
        3,
        vec![RestoreEntry {
            id: "t1".into(),
            kind: super::super::model::TabKind::Web,
            title: "Restore".into(),
            url: Some("https://example.org/restore".into()),
            path: None,
            pinned: false,
            zoom: 1.0,
            status: super::super::model::RestoreStatus::Restorable,
            reason: None,
            read_only_reason: None,
            source: None,
        }],
        Some("t1".into()),
    );
    history.save_pending(&pending).unwrap();
    let removed = history.clear_history().unwrap();
    assert_eq!(removed, 1);
    // Late visit callback captured before the clear is ignored.
    assert!(
        history
            .add_visit("https://example.org/late", "Late", NOW, generation)
            .unwrap()
            .is_none()
    );
    let page = history.read_history(None, None, None, None, NOW).unwrap();
    assert_eq!(page.total, Some(0));
    assert_eq!(history.pop_recent_closed().unwrap(), None);
    // Independent pending restore survives clearing history.
    assert_eq!(
        history
            .load_pending()
            .unwrap()
            .unwrap()
            .unwrap()
            .entries
            .len(),
        1
    );
    // A fresh visit after the clear is recorded with the new generation.
    let next_generation = history.history_generation().unwrap();
    assert_eq!(next_generation, generation + 1);
    assert!(
        history
            .add_visit("https://example.org/new", "New", NOW, next_generation)
            .unwrap()
            .is_some()
    );
}

#[test]
fn recently_closed_is_lifo_safe_get_only_and_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut history) = store(&dir);
    // Credentials, non-HTTP schemes and invalid URLs are never stored.
    for bad in [
        "https://user:pass@example.org/",
        "javascript:alert(1)",
        "file:///tmp/a.html",
        "not a url",
    ] {
        assert!(!history.record_closed(bad, "bad", false, 1.0, NOW).unwrap());
    }
    for index in 0..(MAX_RECENT_CLOSED + 5) {
        history
            .record_closed(
                &format!("https://example.org/{index}"),
                &format!("Page {index}"),
                index % 2 == 0,
                1.25,
                NOW + index as u64,
            )
            .unwrap();
    }
    let newest = history.pop_recent_closed().unwrap().unwrap();
    assert_eq!(
        newest.url,
        format!("https://example.org/{}", MAX_RECENT_CLOSED + 4)
    );
    // index 29 is odd → unpinned; the next (index 28) is even → pinned.
    assert!(!newest.pinned);
    let next = history.pop_recent_closed().unwrap().unwrap();
    assert_eq!(
        next.url,
        format!("https://example.org/{}", MAX_RECENT_CLOSED + 3)
    );
    assert!(next.pinned);
    // Oldest entries beyond the cap were trimmed.
    for _ in 0..(MAX_RECENT_CLOSED - 2) {
        assert!(history.pop_recent_closed().unwrap().is_some());
    }
    assert!(history.pop_recent_closed().unwrap().is_none());
    // Remove one explicit history entry by id.
    let generation = history.history_generation().unwrap();
    let entry = history
        .add_visit("https://example.org/x", "X", NOW, generation)
        .unwrap()
        .unwrap();
    let removed = history.remove_history(&entry.id).unwrap();
    assert_eq!(removed.url, "https://example.org/x");
    assert_eq!(
        history.remove_history(&entry.id).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn corrupt_rows_are_isolated_and_readable_entries_survive() {
    let dir = tempfile::tempdir().unwrap();
    let (_paths, mut history) = store(&dir);
    let generation = history.history_generation().unwrap();
    history
        .add_visit("https://example.org/good", "Good", NOW, generation)
        .unwrap();
    history
        .add_visit("https://example.org/bad", "Bad", NOW - 10, generation)
        .unwrap();
    history
        .conn
        .execute(
            "UPDATE history SET url_enc = 'v1:AAAA' WHERE url_enc LIKE 'v1:%' AND id IN
             (SELECT id FROM history ORDER BY visited_at ASC LIMIT 1)",
            [],
        )
        .unwrap();
    let page = history.read_history(None, None, None, None, NOW).unwrap();
    // One entry remains readable; the corrupt row is quarantined.
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].url, "https://example.org/good");
    let isolated: i64 = history
        .conn
        .query_row("SELECT COUNT(*) FROM corrupted_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(isolated >= 1);
}
