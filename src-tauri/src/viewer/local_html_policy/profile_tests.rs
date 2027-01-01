use super::*;
use crate::{backup::legacy_browser::omit_legacy_snapshot_rows, session::db::init_db};
use rusqlite::Connection;

fn sample() -> LegacyInput {
    LegacyInput {
        rows: LegacyRows::NoCatalog(Evidence::Value(LegacyRow {
            revision: 3,
            scripts: Some(false),
            link: Some(Link::System),
        })),
        marker: Evidence::Missing,
        file_open_scripts: Evidence::Missing,
    }
}

#[test]
fn session_bootstrap_creates_only_the_schema_and_keeps_a_committed_policy_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.sqlite");
    let mut db = Connection::open(&path).unwrap();
    init_db(&db).unwrap();
    assert_eq!(read(&db).unwrap(), None);
    let legacy = read_legacy_row(&db);
    assert_eq!(legacy, Evidence::Missing);
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM main.sqlite_schema WHERE name COLLATE NOCASE IN
            ('browser_preferences', 'browser_bookmarks', 'browser_download_display')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "new Core profiles must not create retired tables");
    let committed = initialize_once(&mut db, |_| Ok(sample())).unwrap();
    drop(db);

    let mut reopened = Connection::open(&path).unwrap();
    init_db(&reopened).unwrap();
    let loaded = initialize_once(&mut reopened, |_| panic!("already committed")).unwrap();
    assert_eq!(loaded, committed);
    assert_eq!(legacy, read_legacy_row(&reopened));
}

#[test]
fn staged_backup_keeps_the_committed_core_policy_and_discards_legacy_preferences() {
    let mut staged = Connection::open_in_memory().unwrap();
    init_db(&staged).unwrap();
    // Only a historical profile supplies the old row. A fresh Core startup
    // must neither synthesize it nor recreate it after a sanitized restore.
    staged
        .execute_batch(
            r#"CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
             revision INTEGER, link_target TEXT, local_html TEXT);
           INSERT INTO browser_preferences VALUES(1,1,3,'system','{"scripts":false}');"#,
        )
        .unwrap();
    let policy = initialize_once(&mut staged, |_| Ok(sample())).unwrap();
    assert!(matches!(read_legacy_row(&staged), Evidence::Value(_)));
    omit_legacy_snapshot_rows(&staged).unwrap();
    assert_eq!(read_legacy_row(&staged), Evidence::Missing);
    assert_eq!(read(&staged).unwrap(), Some(policy.clone()));
    init_db(&staged).unwrap();
    assert_eq!(read_legacy_row(&staged), Evidence::Missing);
    assert_eq!(
        initialize_once(&mut staged, |_| panic!("reimport")).unwrap(),
        policy
    );
}

#[test]
fn temporary_names_never_redirect_persistent_reads_or_writes() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    db.execute_batch(
        "CREATE TEMP TABLE core_document_preferences AS SELECT * FROM main.core_document_preferences;
         INSERT INTO temp.core_document_preferences VALUES (1,1,8,1,'plugin','migrated',0);"
    ).unwrap();
    let policy = initialize_once(&mut db, |_| Ok(sample())).unwrap();
    assert_eq!(
        (policy.revision, policy.scripts, policy.link),
        (1, false, Link::System)
    );
    assert!(matches!(
        write(&mut db, 1, false, Link::Ask),
        Ok(WriteOutcome::Accepted(_))
    ));
    assert_eq!(
        db.query_row(
            "SELECT revision FROM temp.core_document_preferences",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        8
    );
    db.execute_batch("DROP TABLE temp.core_document_preferences;")
        .unwrap();
    assert_eq!(read(&db).unwrap().unwrap().revision, 2);
}

#[test]
fn a_suppressed_or_redirected_initial_insert_never_claims_a_committed_policy() {
    for trigger in [
        "CREATE TRIGGER ignore_insert BEFORE INSERT ON core_document_preferences
            BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER alter_insert AFTER INSERT ON core_document_preferences
            BEGIN UPDATE core_document_preferences SET scripts=1; END;",
        "CREATE TEMP TRIGGER temp_insert AFTER INSERT ON main.core_document_preferences
            BEGIN DELETE FROM other; END;",
    ] {
        let mut db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        db.execute_batch("CREATE TABLE other(id INTEGER); INSERT INTO other VALUES(7);")
            .unwrap();
        db.execute_batch(trigger).unwrap();
        assert!(initialize_once(&mut db, |_| Ok(sample())).is_err());
        assert_eq!(read(&db).unwrap(), None);
        assert_eq!(
            db.query_row("SELECT id FROM other", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            7
        );
        db.execute_batch(
            "DROP TRIGGER IF EXISTS ignore_insert;
                          DROP TRIGGER IF EXISTS alter_insert;
                          DROP TRIGGER IF EXISTS temp_insert;",
        )
        .unwrap();
        let current = initialize_once(&mut db, |_| Ok(sample())).unwrap();
        assert_eq!(
            (current.revision, current.scripts, current.link),
            (1, false, Link::System)
        );
    }
}

#[test]
fn a_redirected_revision_update_cannot_commit_or_reenable_scripts() {
    let mut db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    let first = initialize_once(&mut db, |_| Ok(sample())).unwrap();
    db.execute_batch(
        "CREATE TRIGGER rewrite AFTER UPDATE ON core_document_preferences
        BEGIN UPDATE core_document_preferences SET scripts=1,revision=99; END;",
    )
    .unwrap();
    assert!(write(&mut db, first.revision, false, Link::Ask).is_err());
    assert_eq!(read(&db).unwrap(), Some(first.clone()));
    db.execute_batch("DROP TRIGGER rewrite;").unwrap();
    let WriteOutcome::Accepted(next) = write(&mut db, first.revision, false, Link::Ask).unwrap()
    else {
        panic!("the same revision must remain retryable")
    };
    assert_eq!(
        (next.revision, next.scripts, next.link),
        (2, false, Link::Ask)
    );
}

#[test]
fn malformed_committed_tables_do_not_trigger_legacy_import_or_return_script_authority() {
    for sql in [
        "CREATE VIEW core_document_preferences AS SELECT 1 AS id, 1 AS schema_version, 1 AS revision, 1 AS scripts, 'system' AS link_target, 'migrated' AS migration, 0 AS link_warning;",
        "CREATE TABLE core_document_preferences(id, schema_version, revision, scripts, link_target, migration, link_warning);
         INSERT INTO core_document_preferences VALUES (1,1,1,1,'system','migrated',0),(1,1,1,0,'ask','invalid',1);",
        "CREATE TABLE core_document_preferences(id INTEGER PRIMARY KEY, schema_version, revision, scripts, link_target, migration, link_warning);
         INSERT INTO core_document_preferences VALUES (1,1,1,1,'system','migrated',0),(2,1,1,0,'ask','invalid',1);",
        "CREATE TABLE core_document_preferences(id INTEGER PRIMARY KEY, schema_version, revision, scripts INTEGER GENERATED ALWAYS AS (1), link_target, migration, link_warning);
         INSERT INTO core_document_preferences VALUES (1,1,1,'system','migrated',0);",
    ] {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(sql).unwrap();
        assert!(initialize_once(&mut db, |_| panic!("invalid table is not absence")).is_err());
        assert!(read(&db).is_err());
        assert!(write(&mut db, 1, false, Link::Ask).is_err());
    }
}
