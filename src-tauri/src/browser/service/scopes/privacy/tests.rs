use super::*;
use crate::browser::tests::harness::Harness;
fn setup() -> (Harness, BrowserRuntime, Targets) {
    let h = Harness::new();
    let r = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let t = r.privacy_targets(MAIN_WINDOW).unwrap();
    r.apply_directory(
        None,
        MAIN_WINDOW,
        "new-clear-identity",
        t.revision,
        identity::IdentityAction::Create {
            name: "Second".into(),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap();
    let t = r.privacy_targets(MAIN_WINDOW).unwrap();
    (h, r, t)
}
fn pick(t: &Targets, categories: Vec<Category>, range: Range) -> Selection {
    Selection {
        revision: t.revision,
        identities: vec![t.current.clone()],
        categories,
        range,
    }
}
fn count(s: &BrowserService) -> i64 {
    HistoryStore::open_for_clear(&s.paths)
        .unwrap()
        .conn
        .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
        .unwrap()
}
#[test]
fn cold_history_clear_keeps_other_identities_older_rows_files_and_post_review_visits() {
    let (h, r, t) = setup();
    let cur = r.scope(&t.current).unwrap();
    let other = r
        .scope(&t.identities.iter().find(|v| v.0 != t.current).unwrap().0)
        .unwrap();
    let now = crate::browser::store::now_ms();
    for s in [&cur, &other] {
        let mut db = HistoryStore::open(&s.paths).unwrap();
        let rev = db.history_generation().unwrap();
        for (n, path) in [(now - 4_000_000, "old"), (now - 1_000, "fresh")] {
            db.add_visit(&format!("https://example.test/{path}"), path, n, rev)
                .unwrap()
                .unwrap();
        }
    }
    let owned = h.dir.path().join("finished-download.txt");
    std::fs::write(&owned, b"original").unwrap();
    let plan = r
        .privacy_review(MAIN_WINDOW, pick(&t, vec![Category::History], Range::Hour))
        .unwrap();
    let mut db = HistoryStore::open(&cur.paths).unwrap();
    let generation = db.history_generation().unwrap();
    db.add_visit(
        "https://example.test/after",
        "after",
        plan.until + 1000,
        generation,
    )
    .unwrap()
    .unwrap();
    drop(db);
    assert!(
        r.privacy_apply(None, "browser-unknown", &plan.token, false)
            .is_err()
    );
    let out = r
        .privacy_apply(None, MAIN_WINDOW, &plan.token, false)
        .unwrap();
    assert_eq!(out.cleared.len(), 1);
    assert!(out.failed.is_empty());
    assert_eq!(count(&cur), 2);
    assert_eq!(count(&other), 2);
    assert_eq!(std::fs::read(&owned).unwrap(), b"original");
    assert!(
        r.privacy_apply(None, MAIN_WINDOW, &plan.token, false)
            .is_err()
    );
    assert!(!cur.lock().started && !other.lock().started);
    let mut db = HistoryStore::open_for_clear(&cur.paths).unwrap();
    assert!(
        db.add_visit("https://example.test/late", "late", now, generation)
            .unwrap()
            .is_none()
    );
}
#[test]
fn coarse_cleanup_requires_separate_approval_and_retry_cannot_repeat_successes() {
    let (_h, r, t) = setup();
    let s = r.scope(&t.current).unwrap();
    s.test.lock().unwrap().clear_site_error = Some(BrowserError::storage("native-fixture"));
    let plan = r
        .privacy_review(
            MAIN_WINDOW,
            pick(&t, vec![Category::History, Category::Cookies], Range::Day),
        )
        .unwrap();
    assert_eq!(plan.range, Range::Day);
    assert!(plan.broader);
    assert!(
        r.privacy_apply(None, MAIN_WINDOW, &plan.token, false)
            .is_err()
    );
    let out = r
        .privacy_apply(None, MAIN_WINDOW, &plan.token, true)
        .unwrap();
    assert_eq!(out.cleared.len(), 1);
    assert_eq!(out.failed.len(), 1);
    let retry = out.retry.unwrap();
    assert_eq!(retry.pairs.len(), 1);
    assert_eq!(retry.pairs[0].category, Category::Cookies);
    assert_eq!(retry.range, plan.range);
    assert_eq!(retry.until, plan.until);
    assert!(
        r.privacy_apply(None, MAIN_WINDOW, &plan.token, true)
            .is_err()
    );
    assert!(
        r.privacy_apply(None, MAIN_WINDOW, &retry.token, false)
            .is_err()
    );
    s.test.lock().unwrap().clear_site_error = None;
    let done = r
        .privacy_apply(None, MAIN_WINDOW, &retry.token, true)
        .unwrap();
    assert_eq!(done.cleared, retry.pairs);
    assert!(done.failed.is_empty());
}
