use super::*;
use crate::browser::{portable_backup as export, service::BrowserRuntime, tests::harness::Harness};
#[test]
fn fresh_runtime_consumes_archive_once_without_reusing_website_stores_or_grants() {
    let h = Harness::new();
    let a = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    a.open_window(None, &h.db, &h.vault, "main", "source", None, None, None)
        .unwrap();
    let s = a.service_for("main").unwrap();
    s.settings(&h.db, |db| {
        store::add_bookmark(db, "Portable", "https://book.example/")?;
        Ok(())
    })
    .unwrap();
    let old = s.scoped_id().unwrap().to_string();
    let scoped = identity::storage::scoped_paths(&h.paths, &old).unwrap();
    let witness = super::super::paths::sites_root(&scoped).join("fixture-login");
    fs::write(&witness, b"old-site-only").unwrap();
    let user = h.paths.data.join("user-saved.txt");
    fs::write(&user, b"keep me").unwrap();
    let mut history = HistoryStore::open(&scoped).unwrap();
    let now = store::now_ms();
    let g = history.history_generation().unwrap();
    history
        .add_visit("https://history.example/", "Visit", now, g)
        .unwrap()
        .unwrap();
    drop(history);
    let data = export::export(&h.paths, true).unwrap().unwrap();
    let archive = p::encode(&data).unwrap();
    let plan = Plan {
        operation: uuid::Uuid::new_v4().simple().to_string(),
        digest: hex::encode(Sha256::digest(&archive)),
        map: mapping::sources(&data)
            .into_iter()
            .map(|k| (k.to_string(), identity::new_id("idn")))
            .collect(),
    };
    let journal = serde_json::to_vec(&plan).unwrap();
    files::new_file(&h.paths.data.join(PAYLOAD), &archive).unwrap();
    files::new_file(&h.paths.data.join(PLAN), &journal).unwrap();
    let b = BrowserRuntime::new(h.paths.clone(), identity::new_id("generation"));
    b.open_window(None, &h.db, &h.vault, "main", "restored", None, None, None)
        .unwrap();
    let s = b.service_for("main").unwrap();
    let id = s.scoped_id().unwrap();
    assert_ne!(old, id);
    assert_eq!(id, plan.target(&old).unwrap());
    assert_eq!(
        s.settings(&h.db, store::list_bookmarks).unwrap()[0].title,
        "Portable"
    );
    let into = identity::storage::scoped_paths(&h.paths, id).unwrap();
    assert!(
        !super::super::paths::sites_root(&into)
            .join("fixture-login")
            .exists()
    );
    assert_eq!(
        HistoryStore::backup_visits(&into, 10, now).unwrap()[0].url,
        "https://history.example/"
    );
    assert_eq!(fs::read(&witness).unwrap(), b"old-site-only");
    assert_eq!(fs::read(&user).unwrap(), b"keep me");
    let catalog = s.identity_list().unwrap();
    assert!(catalog.cleanup_pending.contains(&old));
    assert!(!h.paths.data.join(PAYLOAD).exists());
    assert!(!h.paths.data.join(PLAN).exists());
    // Simulate a crash immediately after the atomic catalog commit.
    files::new_file(&h.paths.data.join(PAYLOAD), &archive).unwrap();
    files::new_file(&h.paths.data.join(PLAN), &journal).unwrap();
    let second = identity::directory::load_or_create(&h.paths).unwrap();
    assert_eq!(second.default_id, id);
    assert_eq!(second.revision, catalog.revision);
    assert_eq!(
        HistoryStore::backup_visits(&into, 10, now).unwrap().len(),
        1
    );
}
#[test]
fn invalid_restore_does_not_mutate_the_live_catalog_and_unknown_scratch_is_retained() {
    let h = Harness::new();
    let before = identity::directory::load_or_create(&h.paths).unwrap();
    files::new_file(&h.paths.data.join(PAYLOAD), b"{}").unwrap();
    assert!(identity::directory::load_or_create(&h.paths).is_err());
    assert_eq!(
        identity::storage::read_directory_file::<identity::directory::StoredDirectory>(&h.paths)
            .unwrap(),
        Some(before)
    );
    let stage = identity::storage::identities_root(&h.paths).join(".restore-stage-fixture");
    files::prepare_stage(&h.paths, &stage, b"owned").unwrap();
    fs::write(stage.join("user-file"), b"never remove").unwrap();
    assert!(files::prepare_stage(&h.paths, &stage, b"owned").is_err());
    assert_eq!(fs::read(stage.join("user-file")).unwrap(), b"never remove");
}
#[test]
fn session_snapshot_excludes_old_browser_rows_without_modifying_other_tables() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("staged.sqlite");
    let c = rusqlite::Connection::open(&path).unwrap();
    store::init_tables(&c).unwrap();
    store::add_bookmark(&c, "legacy-unique-fixture", "https://legacy.example/").unwrap();
    c.execute_batch(
        "CREATE TABLE unrelated(value TEXT);INSERT INTO unrelated VALUES('unchanged');",
    )
    .unwrap();
    crate::backup::legacy_browser::omit_legacy_snapshot_rows(&c).unwrap();
    assert!(store::list_bookmarks(&c).unwrap().is_empty());
    assert_eq!(
        c.query_row("SELECT value FROM unrelated", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "unchanged"
    );
    drop(c);
    assert!(
        !fs::read(path)
            .unwrap()
            .windows(b"legacy-unique-fixture".len())
            .any(|s| s == b"legacy-unique-fixture")
    );
}
