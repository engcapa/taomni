use super::*;
use crate::runtime::paths::ProfilePaths;
use crate::viewer::local_html_policy::{
    Evidence, LegacyInput, LegacyRows, Link, Status, init_schema, initialize_once, link_choice,
};

fn old(scripts: Evidence<bool>) -> LegacyInput {
    LegacyInput {
        rows: LegacyRows::NoCatalog(Evidence::Missing),
        marker: Evidence::Missing,
        file_open_scripts: scripts,
    }
}

fn app() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    db
}

#[test]
fn reading_and_saving_before_migration_touch_only_the_explicit_choice() {
    let mut db = app();
    db.execute_batch(
        "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, local_html TEXT);
         INSERT INTO browser_preferences VALUES (1,'opaque legacy policy');",
    )
    .unwrap();
    let first = read(&db).unwrap();
    assert_eq!(
        first,
        Selection::Pending {
            revision: 0,
            scripts: false
        }
    );
    assert_eq!(pending(&db).unwrap(), None);
    assert_eq!(storage::read(&db).unwrap(), None);
    let (accepted, chosen) = save(&mut db, &first.version(), true).unwrap();
    assert!(accepted);
    assert_eq!(
        chosen,
        Selection::Pending {
            revision: 1,
            scripts: true
        }
    );
    assert_eq!(
        save(&mut db, &first.version(), false).unwrap(),
        (false, chosen.clone())
    );
    assert_eq!(read(&db).unwrap(), chosen);
    assert_eq!(storage::read(&db).unwrap(), None);
    let raw = db
        .query_row("SELECT local_html FROM browser_preferences", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
    assert_eq!(raw, "opaque legacy policy");
}

#[test]
fn reopening_then_migrating_preserves_both_independent_preferences_in_one_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    let file = paths.data.join("taomni.db");
    let mut db = Connection::open(&file).unwrap();
    init_schema(&db).unwrap();
    let link = link_choice::read(&db, &paths).unwrap();
    let (_, first) = save(&mut db, "pending:0", true).unwrap();
    let (_, second) = save(&mut db, &first.version(), false).unwrap();
    let selected =
        link_choice::save(&mut db, &paths, &link.revision, link_choice::Choice::System).unwrap();
    assert!(selected.accepted);
    drop(db);
    let mut db = Connection::open(&file).unwrap();
    assert_eq!(read(&db).unwrap(), second);
    assert!(initialize_once(&mut db, |_| Ok(old(Evidence::Unreadable))).is_err());
    assert_eq!(read(&db).unwrap(), second);
    assert_eq!(link_choice::read(&db, &paths).unwrap(), selected.preference);
    db.execute_batch(
        "CREATE TRIGGER abort_script BEFORE DELETE ON core_document_script_choice
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert!(initialize_once(&mut db, |_| Ok(old(Evidence::Value(true)))).is_err());
    assert_eq!(storage::read(&db).unwrap(), None);
    assert_eq!(link_choice::read(&db, &paths).unwrap(), selected.preference);
    db.execute_batch("DROP TRIGGER abort_script").unwrap();
    let policy = initialize_once(&mut db, |_| Ok(old(Evidence::Value(true)))).unwrap();
    assert_eq!(policy.revision, 3);
    assert!(!policy.scripts);
    assert_eq!(policy.link, Link::System);
    assert_eq!(policy.migration, Status::Migrated);
    assert_eq!(pending(&db).unwrap(), None);
    assert_eq!(
        save(&mut db, &second.version(), true).unwrap(),
        (false, Selection::Committed(policy))
    );
}

#[test]
fn a_scoped_script_edit_preserves_every_other_field_and_catches_link_changes() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    let mut db = app();
    db.execute_batch("INSERT INTO core_document_preferences VALUES(1,1,7,1,'plugin','conflict',1)")
        .unwrap();
    let (_, saved) = save(&mut db, "document:7", false).unwrap();
    assert_eq!(
        saved,
        Selection::Committed(Policy {
            revision: 8,
            scripts: false,
            migration: Status::Conflict,
            link: Link::Plugin,
            link_warning: true,
        })
    );
    let selected =
        link_choice::save(&mut db, &paths, "document:8", link_choice::Choice::Ask).unwrap();
    assert!(selected.accepted);
    let (accepted, newer) = save(&mut db, &saved.version(), true).unwrap();
    assert!(!accepted);
    assert_eq!(
        newer,
        Selection::Committed(Policy {
            revision: 9,
            scripts: false,
            migration: Status::Conflict,
            link: Link::Ask,
            link_warning: false,
        })
    );
}

#[test]
fn no_schema_repair_false_success_trigger_or_wrapped_receipt() {
    let mut db = app();
    db.execute_batch("CREATE TRIGGER ignore_script BEFORE INSERT ON core_document_script_choice BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(save(&mut db, "pending:0", true).is_err());
    assert_eq!(pending(&db).unwrap(), None);
    db.execute_batch(
        "DROP TRIGGER ignore_script;
         INSERT INTO core_document_script_choice VALUES(1,9223372036854775807,0);",
    )
    .unwrap();
    assert!(save(&mut db, "pending:9223372036854775807", true).is_err());
    assert!(initialize_once(&mut db, |_| Ok(old(Evidence::Missing))).is_err());
    assert_eq!(pending(&db).unwrap(), Some((i64::MAX as u64, false)));
    db.execute_batch(
        "DROP TABLE core_document_script_choice;
        CREATE VIEW core_document_script_choice AS SELECT 1 AS id,1 AS revision,1 AS scripts;",
    )
    .unwrap();
    assert!(read(&db).is_err());
    assert!(save(&mut db, "pending:1", true).is_err());
}
