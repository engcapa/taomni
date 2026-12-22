//! Published backup entry, registered browser partitions, and restart-time privacy.
use rusqlite::Connection;
use tempfile::tempdir;

#[test]
fn browser_data_follows_main_db_backup_but_private_and_sites_stay_out() {
    use crate::backup::engine::{StagedFile, pack_staged_archive};
    use crate::backup::restore::{apply_pending_restore, inspect_archive, stage_restore_to_dir};
    use crate::browser::model::BrowserPreferences;
    use crate::browser::{checkpoint, history, paths as browser_paths, preferences, store};

    let dir = tempdir().unwrap();
    let app_data = dir.path().to_path_buf();
    let db_path = app_data.join("taomni.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        store::init_tables(&conn).unwrap();
        let mut prefs = BrowserPreferences::default();
        prefs.link_target = "system".into();
        preferences::write_preferences(&conn, 0, &prefs).unwrap();
        store::add_bookmark(&conn, "Docs", "https://example.org/docs").unwrap();
    }
    let base = crate::runtime::paths::ProfilePaths::isolated(&app_data);
    let directory = crate::browser::identity::directory::load_or_create(&base).unwrap();
    let profile_paths =
        crate::browser::identity::storage::scoped_paths(&base, &directory.default_id).unwrap();
    let legacy_site = browser_paths::sites_dir(&base, "unregistered-legacy");
    std::fs::create_dir_all(&legacy_site).unwrap();
    std::fs::write(legacy_site.join("keep"), b"untouched legacy fixture").unwrap();
    {
        let mut history_store = history::HistoryStore::open(&profile_paths).unwrap();
        let generation = history_store.history_generation().unwrap();
        history_store
            .add_visit(
                "https://example.org/seen",
                "Seen",
                1_800_000_000_000,
                generation,
            )
            .unwrap();
        history_store
            .save_pending(&checkpoint::PendingData::new(3, Vec::new(), None))
            .unwrap();
    }
    let sites = browser_paths::sites_dir(&profile_paths, "profile-1");
    std::fs::create_dir_all(&sites).unwrap();
    std::fs::write(sites.join("cookies"), b"secret").unwrap();

    // The backup stages only the main database; browser private/site data are
    // never explicit archive entries.
    let staged_db = dir.path().join("staged-taomni.db");
    std::fs::copy(&db_path, &staged_db).unwrap();
    let archive = dir.path().join("browser-scope.taobak");
    pack_staged_archive(
        &[StagedFile {
            archive_path: "databases/taomni.db".into(),
            disk_path: staged_db,
        }],
        "0.6.6",
        "core",
        None,
        &archive,
    )
    .unwrap();
    let inspected = inspect_archive(&archive, None).unwrap();
    let names: Vec<&str> = inspected
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(names, vec!["databases/taomni.db"]);
    assert!(names.iter().all(|name| !name.starts_with("browser/")));

    // Mutate the live database, restore, and verify bookmarks/preferences came
    // back with the main database while old restore state was cleared.
    Connection::open(&db_path)
        .unwrap()
        .execute("DELETE FROM browser_bookmarks", [])
        .unwrap();
    stage_restore_to_dir(&app_data, &archive, None).unwrap();
    // A temporarily unreadable identity directory is NOT a successful privacy
    // cleanup. Preserve the already-committed journal for restart-time retry.
    let directory_file = crate::browser::identity::storage::directory_path(&base);
    let saved_directory = std::fs::read(&directory_file).unwrap();
    std::fs::write(&directory_file, b"temporarily unavailable").unwrap();
    let error = apply_pending_restore(&app_data).unwrap_err();
    assert!(error.contains("Browser privacy cleanup"), "{error}");
    assert!(
        app_data
            .join(crate::backup::restore::JOURNAL_FILE)
            .is_file()
    );
    assert!(
        app_data
            .join(crate::backup::restore::RESTORE_INTENT_FILE)
            .is_file()
    );
    std::fs::write(&directory_file, saved_directory).unwrap();
    apply_pending_restore(&app_data).unwrap();
    assert!(!app_data.join(crate::backup::restore::JOURNAL_FILE).exists());
    assert!(
        !app_data
            .join(crate::backup::restore::RESTORE_INTENT_FILE)
            .exists()
    );
    assert_eq!(
        std::fs::read(legacy_site.join("keep")).unwrap(),
        b"untouched legacy fixture"
    );
    let restored = Connection::open(&db_path).unwrap();
    assert_eq!(store::list_bookmarks(&restored).unwrap().len(), 1);
    assert_eq!(
        preferences::read_preferences(&restored)
            .unwrap()
            .link_target,
        "system"
    );
    let mut history_store = history::HistoryStore::open(&profile_paths).unwrap();
    assert!(matches!(
        history_store.load_pending().unwrap(),
        checkpoint::PendingLookup::Ok(None)
    ));
    assert!(history_store.site_clear_pending());
    // Old local history/site files are not deleted by restore; site data is
    // cleared through the retryable marker on the next browser open.
    assert!(sites.exists());
    let old_visit_still_local: i64 = history_store
        .read_history(None, None, None, None, 1_800_000_000_000)
        .unwrap()
        .entries
        .len() as i64;
    assert_eq!(old_visit_still_local, 1);
}

#[test]
fn restore_rejects_archive_entries_under_browser_private_or_sites() {
    use crate::backup::engine::{StagedFile, pack_staged_archive};
    use crate::backup::restore::{apply_pending_restore, stage_restore_to_dir};

    let dir = tempdir().unwrap();
    let app_data = dir.path().to_path_buf();
    let db_path = app_data.join("taomni.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE marker (id INTEGER PRIMARY KEY); INSERT INTO marker VALUES (1);",
        )
        .unwrap();
    }
    let staged_db = dir.path().join("staged-taomni.db");
    std::fs::copy(&db_path, &staged_db).unwrap();
    let evil = dir.path().join("evil-key");
    std::fs::write(&evil, b"attacker-controlled").unwrap();
    let archive = dir.path().join("evil.taobak");
    pack_staged_archive(
        &[
            StagedFile {
                archive_path: "databases/taomni.db".into(),
                disk_path: staged_db,
            },
            StagedFile {
                archive_path: "browser/private/key".into(),
                disk_path: evil,
            },
        ],
        "0.6.6",
        "core",
        None,
        &archive,
    )
    .unwrap();
    let error = stage_restore_to_dir(&app_data, &archive, None).unwrap_err();
    assert!(error.contains("Unsupported Taomni backup entry"), "{error}");
    assert!(
        !app_data
            .join(crate::backup::restore::RESTORE_INTENT_FILE)
            .exists()
    );
    assert!(!app_data.join(crate::backup::restore::JOURNAL_FILE).exists());
    // No rejected payload can cross the restart boundary or replace live data.
    apply_pending_restore(&app_data).unwrap();
    let marker: i64 = Connection::open(&db_path)
        .unwrap()
        .query_row("SELECT id FROM marker", [], |row| row.get(0))
        .unwrap();
    assert_eq!(marker, 1);
    // The malicious key never reaches the profile's browser private root.
    assert!(
        !crate::browser::paths::key_path(&crate::runtime::paths::ProfilePaths::isolated(&app_data))
            .exists()
    );
}
