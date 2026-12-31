//! Historical Core databases remain readable. Restore completion must never
//! open, clear or repair a retired browser identity or publish an inbox.
use rusqlite::Connection;
use tempfile::tempdir;

#[test]
fn historical_main_database_round_trips_without_touching_existing_private_data() {
    use crate::backup::engine::{StagedFile, pack_staged_archive};
    use crate::backup::manifest::file_sha256;
    use crate::backup::restore::{apply_pending_restore, inspect_archive, stage_restore_to_dir};
    use std::fs;

    let dir = tempdir().unwrap();
    let root = dir.path();
    let db_path = root.join("taomni.db");
    let legacy = root.join("historical.db");
    Connection::open(&legacy).unwrap().execute_batch(
        "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
            revision INTEGER, link_target TEXT, local_html TEXT);
         INSERT INTO browser_preferences VALUES(1,1,4,'system','{\"scripts\":false}');
         CREATE TABLE browser_bookmarks(id TEXT PRIMARY KEY, title TEXT, url TEXT, created_at INTEGER);
         INSERT INTO browser_bookmarks VALUES('old','Docs','https://example.org/docs',1);
         CREATE TABLE retained(value TEXT);
         INSERT INTO retained VALUES('unrelated session data');",
    ).unwrap();
    let original = file_sha256(&legacy).unwrap();
    let sentinels = [
        "browser/identities/directory.json",
        "browser/private/browsing.sqlite",
        "browser/private/key",
        "browser/sites/profile-1/cookies",
        "browser/identities/a/private/browsing.sqlite",
        "browser/identities/a/sites/profile-1/cookies",
        ".browser-restore-v1.json",
        ".browser-restore-plan-v1.json",
    ];
    for name in sentinels {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("unreadable historical format: {name}")).unwrap();
    }
    let archive = root.join("legacy-main.taobak");
    pack_staged_archive(
        &[StagedFile {
            archive_path: "databases/taomni.db".into(),
            disk_path: legacy.clone(),
        }],
        "0.6.6",
        "core",
        None,
        &archive,
    )
    .unwrap();
    let archive_sha = file_sha256(&archive).unwrap();
    let inspected = inspect_archive(&archive, None).unwrap();
    assert_eq!(inspected.files.len(), 1);
    assert_eq!(inspected.files[0].path, "databases/taomni.db");
    assert!(
        stage_restore_to_dir(root, &archive, None)
            .unwrap()
            .restart_required
    );
    apply_pending_restore(root).unwrap();
    apply_pending_restore(root).unwrap();
    assert!(!root.join(crate::backup::restore::JOURNAL_FILE).exists());
    assert!(
        !root
            .join(crate::backup::restore::RESTORE_INTENT_FILE)
            .exists()
    );

    let restored = Connection::open(&db_path).unwrap();
    crate::session::db::init_db(&restored).unwrap();
    for (query, expected) in [
        ("SELECT link_target FROM browser_preferences", "system"),
        (
            "SELECT url FROM browser_bookmarks",
            "https://example.org/docs",
        ),
        ("SELECT value FROM retained", "unrelated session data"),
    ] {
        assert_eq!(
            restored
                .query_row(query, [], |row| row.get::<_, String>(0))
                .unwrap(),
            expected
        );
    }
    assert_eq!(file_sha256(&legacy).unwrap(), original);
    assert_eq!(file_sha256(&archive).unwrap(), archive_sha);
    for name in sentinels {
        assert_eq!(
            fs::read_to_string(root.join(name)).unwrap(),
            format!("unreadable historical format: {name}")
        );
    }
}

#[test]
fn committed_journal_finishes_once_without_retrying_retired_browser_cleanup() {
    use crate::backup::restore::{
        JOURNAL_FILE, PENDING_RESTORE_DIR, RESTORE_INTENT_FILE, apply_pending_restore,
    };
    use std::fs;

    let dir = tempdir().unwrap();
    let root = dir.path();
    let identity = root.join("browser/identities/directory.json");
    fs::create_dir_all(identity.parent().unwrap()).unwrap();
    fs::write(&identity, b"unsupported directory").unwrap();
    fs::write(root.join("tunnels.json"), b"already applied").unwrap();
    fs::create_dir(root.join(PENDING_RESTORE_DIR)).unwrap();
    fs::write(root.join(RESTORE_INTENT_FILE), b"obsolete intent").unwrap();
    fs::write(
        root.join(JOURNAL_FILE),
        br#"{"entries":[],"committed":true}"#,
    )
    .unwrap();
    apply_pending_restore(root).unwrap();
    let generation = crate::runtime::generation::current(root).unwrap();
    apply_pending_restore(root).unwrap();
    assert_eq!(
        generation,
        crate::runtime::generation::current(root).unwrap()
    );
    assert_eq!(fs::read(identity).unwrap(), b"unsupported directory");
    assert_eq!(
        fs::read(root.join("tunnels.json")).unwrap(),
        b"already applied"
    );
    for name in [JOURNAL_FILE, PENDING_RESTORE_DIR, RESTORE_INTENT_FILE] {
        assert!(!root.join(name).exists());
    }
}

#[test]
fn old_history_opt_in_is_ignored_without_losing_other_backup_categories() {
    use crate::backup::range::{BackupCustomOptions, resolve_scope_flags};
    let parsed: BackupCustomOptions = serde_json::from_str(
        r#"{"includeBrowserHistory":true,"includeConfigs":true,"includeSessions":true}"#,
    )
    .unwrap();
    assert!(
        serde_json::to_value(&parsed)
            .unwrap()
            .get("includeBrowserHistory")
            .is_none()
    );
    let flags = resolve_scope_flags("custom", Some(parsed));
    assert!(flags.sessions && flags.configs);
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
    assert!(!app_data.join("browser/private/key").exists());
    assert!(!app_data.join("browser").exists());
}
