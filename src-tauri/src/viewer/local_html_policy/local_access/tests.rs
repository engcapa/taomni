use super::*;
use crate::viewer::local_html_policy::init_schema as init_all;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    init_all(&db).unwrap();
    db
}

fn save(db: &Connection, expected: u64, next: Permissions) -> Result<(bool, Row)> {
    save_in(
        db.unchecked_transaction()?,
        expected,
        Permissions::LOCAL,
        next,
    )
}

#[test]
fn a_new_profile_starts_open_without_materializing_a_migration_or_legacy_choice() {
    let db = database();
    let prior = db.total_changes();
    assert_eq!(
        initial(&db).unwrap(),
        Row {
            revision: 0,
            access: Permissions::LOCAL
        }
    );
    assert_eq!(db.total_changes(), prior);
    assert_eq!(super::super::read(&db).unwrap(), None);
    db.execute_batch(
        "CREATE TABLE browser_preferences(id, scripts);
         INSERT INTO browser_preferences VALUES(1, 0);
         INSERT INTO core_document_preferences VALUES(1,1,1,0,'ask','no-source',0);",
    )
    .unwrap();
    assert_eq!(initial(&db).unwrap().access, Permissions::LOCAL);
}

#[test]
fn old_restrictions_and_conflicts_stay_offline_until_the_user_makes_an_explicit_choice() {
    for (migration, old) in [
        ("migrated", 0),
        ("migrated", 1),
        ("conflict", 0),
        ("invalid", 0),
        ("unreadable", 0),
    ] {
        let db = database();
        db.execute(
            "INSERT INTO core_document_preferences VALUES(1,1,9,?1,'system',?2,0)",
            params![old, migration],
        )
        .unwrap();
        assert_eq!(initial(&db).unwrap().access, Permissions::OFFLINE);
        let desired = Permissions {
            network: true,
            ..Permissions::OFFLINE
        };
        let (accepted, stored) = save_in(
            db.unchecked_transaction().unwrap(),
            0,
            Permissions::OFFLINE,
            desired,
        )
        .unwrap();
        assert!(accepted);
        assert_eq!(
            stored,
            Row {
                revision: 1,
                access: desired
            }
        );
        assert_eq!(initial(&db).unwrap(), stored);
        let original = super::super::read(&db).unwrap().unwrap();
        assert_eq!(original.revision, 9);
        assert_eq!(original.scripts, old == 1);
    }
    let db = database();
    db.execute_batch("INSERT INTO core_document_script_choice VALUES(1,2,0)")
        .unwrap();
    assert_eq!(initial(&db).unwrap().access, Permissions::OFFLINE);
}

#[test]
fn revisions_are_exact_under_concurrent_writes_and_survive_a_profile_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("taomni.db");
    let first = Connection::open(&path).unwrap();
    init_all(&first).unwrap();
    let other = Connection::open(&path).unwrap();
    let resources_off = Permissions {
        resources: false,
        ..Permissions::LOCAL
    };
    let (accepted, written) = save(&first, 0, resources_off).unwrap();
    assert!(accepted);
    assert_eq!(
        save(&other, 0, Permissions::OFFLINE).unwrap(),
        (false, written)
    );
    assert_eq!(save(&other, 1, resources_off).unwrap(), (true, written));
    let next = Permissions {
        network: false,
        ..resources_off
    };
    let (accepted, new) = save(&other, 1, next).unwrap();
    assert!(accepted);
    assert_eq!(new.revision, 2);
    drop(first);
    drop(other);
    let reopened = Connection::open(&path).unwrap();
    init_all(&reopened).unwrap();
    assert_eq!(initial(&reopened).unwrap(), new);
}

#[test]
fn invalid_storage_and_suppressed_writes_are_not_interpreted_as_default_permissions() {
    let db = database();
    save(&db, 0, Permissions::OFFLINE).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_write BEFORE UPDATE ON core_local_html_access
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert!(save(&db, 1, Permissions::LOCAL).is_err());
    assert_eq!(initial(&db).unwrap().access, Permissions::OFFLINE);
    db.execute_batch(
        "DROP TRIGGER no_write;
         PRAGMA ignore_check_constraints = ON;
         UPDATE core_local_html_access SET network=2;",
    )
    .unwrap();
    assert!(initial(&db).is_err());
    db.execute_batch(
        "DROP TABLE core_local_html_access;
         CREATE VIEW core_local_html_access AS
             SELECT 1 AS id,1 AS schema_version,5 AS revision,1 AS scripts,1 AS network,1 AS resources;",
    ).unwrap();
    assert!(initial(&db).is_err());
}
