use super::*;
use crate::viewer::local_html_policy::{
    LegacyInput, LegacyRows, Status, init_schema as init_all, initialize_once, read as document,
};
use std::fs;

fn legacy(db: &Connection, target: &str) {
    db.execute_batch(
        "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
          revision INTEGER, link_target TEXT, local_html TEXT);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO browser_preferences VALUES(1,1,7,?1,'invalid html')",
        [target],
    )
    .unwrap();
}

fn app() -> (tempfile::TempDir, ProfilePaths, Connection) {
    let root = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(root.path());
    let db = Connection::open(paths.data.join("taomni.db")).unwrap();
    init_all(&db).unwrap();
    (root, paths, db)
}

fn identity(paths: &ProfilePaths, name: &str, target: &str) {
    let directory = paths.data.join("browser/identities").join(name);
    fs::create_dir_all(&directory).unwrap();
    let db = Connection::open(directory.join("settings.sqlite")).unwrap();
    legacy(&db, target);
}

fn catalog(paths: &ProfilePaths, primary: &str, second: &str) {
    let catalog = serde_json::json!({
        "formatVersion":1,"revision":4,"defaultId":primary,"lastRegularId":second,
        "identities":[{"id":primary,"state":"active","isDefault":true},
                      {"id":second,"state":"active","isDefault":false}]
    });
    fs::write(
        paths.data.join("browser/identities/directory.json"),
        catalog.to_string(),
    )
    .unwrap();
}

fn input() -> LegacyInput {
    LegacyInput {
        rows: LegacyRows::NoCatalog(Evidence::Missing),
        marker: Evidence::Missing,
        file_open_scripts: Evidence::Value(false),
    }
}

#[test]
fn browser_choice_needs_complete_policy_and_is_not_a_generic_write() {
    let (_root, paths, mut db) = app();
    for value in ["plugin", "qualifiedbrowser", "internal"] {
        assert!(serde_json::from_value::<Choice>(serde_json::json!(value)).is_err());
    }
    let first = read(&db, &paths).unwrap();
    assert!(save(&mut db, &paths, &first.revision, Choice::QualifiedBrowser).is_err());
    initialize_once(&mut db, |_| Ok(input())).unwrap();
    let current = read(&db, &paths).unwrap();
    let reply = save(&mut db, &paths, &current.revision, Choice::QualifiedBrowser).unwrap();
    assert!(reply.accepted);
    assert_eq!(reply.preference.target, Link::Plugin);
    assert_eq!(read(&db, &paths).unwrap(), reply.preference);
    assert!(
        !save(&mut db, &paths, &current.revision, Choice::System)
            .unwrap()
            .accepted
    );
}

#[test]
fn a_passive_lookup_preserves_system_and_never_converts_unknown_into_system() {
    for (old, target, warning) in [
        ("system", Link::System, false),
        ("internal", Link::Ask, false),
        ("plugin", Link::Ask, true),
        ("", Link::Ask, true),
        ("weird", Link::Ask, true),
    ] {
        let (_dir, paths, db) = app();
        legacy(&db, old);
        let before = db.total_changes();
        let value = read(&db, &paths).unwrap();
        assert_eq!((value.target, value.warning), (target, warning));
        assert_eq!(db.total_changes(), before);
        assert_eq!(document(&db).unwrap(), None);
        assert_eq!(pending(&db).unwrap(), None);
        assert!(!paths.data.join("browser").exists());
    }
}

#[test]
fn default_ordinary_owner_wins_and_late_or_unstable_identity_reads_do_not_route() {
    let (_dir, paths, mut db) = app();
    legacy(&db, "system");
    identity(&paths, "ordinary-one", "internal");
    identity(&paths, "ordinary-two", "system");
    catalog(&paths, "ordinary-one", "ordinary-two");
    let first = read(&db, &paths).unwrap();
    assert_eq!(first.target, Link::Ask);
    assert!(!first.revision.contains("ordinary-one"));
    catalog(&paths, "ordinary-two", "ordinary-one");
    let stale = save(&mut db, &paths, &first.revision, Choice::Ask).unwrap();
    assert!(!stale.accepted);
    assert_eq!(stale.preference.target, Link::System);
    assert_eq!(pending(&db).unwrap(), None);
    let folder = paths.data.join("browser/identities/ordinary-two");
    let bytes = fs::read(folder.join("settings.sqlite")).unwrap();
    fs::write(folder.join("settings.sqlite-journal"), b"pending").unwrap();
    let unstable = read(&db, &paths).unwrap();
    assert_eq!((unstable.target, unstable.warning), (Link::Ask, true));
    assert_eq!(fs::read(folder.join("settings.sqlite")).unwrap(), bytes);
    assert_eq!(
        fs::read(folder.join("settings.sqlite-journal")).unwrap(),
        b"pending"
    );
    fs::write(
        paths.data.join("browser/identities/directory.json"),
        b"broken",
    )
    .unwrap();
    let unreadable = read(&db, &paths).unwrap();
    assert_eq!((unreadable.target, unreadable.warning), (Link::Ask, true));
}

#[test]
fn explicit_choice_survives_reopen_stale_writes_and_atomic_script_migration() {
    let (_dir, paths, mut db) = app();
    legacy(&db, "internal");
    let original = read(&db, &paths).unwrap();
    let next = save(&mut db, &paths, &original.revision, Choice::System).unwrap();
    assert!(next.accepted);
    assert_eq!(next.preference.target, Link::System);
    assert!(
        !save(&mut db, &paths, &original.revision, Choice::Ask)
            .unwrap()
            .accepted
    );
    assert_eq!(document(&db).unwrap(), None);
    drop(db);
    let mut db = Connection::open(paths.data.join("taomni.db")).unwrap();
    init_all(&db).unwrap();
    assert_eq!(read(&db, &paths).unwrap(), next.preference);
    assert_eq!(
        db.query_row("SELECT link_target FROM browser_preferences", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "internal"
    );
    let mut blocked = input();
    blocked.marker = Evidence::Unreadable;
    assert!(initialize_once(&mut db, |_| Ok(blocked)).is_err());
    assert_eq!(read(&db, &paths).unwrap(), next.preference);
    assert_eq!(document(&db).unwrap(), None);
    let complete = initialize_once(&mut db, |_| Ok(input())).unwrap();
    assert!(!complete.scripts);
    assert_eq!(complete.link, Link::System);
    assert_eq!(complete.migration, Status::Migrated);
    assert_eq!(pending(&db).unwrap(), None);
    let stale = save(&mut db, &paths, &next.preference.revision, Choice::Ask).unwrap();
    assert!(!stale.accepted);
    assert_eq!(stale.preference.target, Link::System);
    assert!(
        save(&mut db, &paths, &stale.preference.revision, Choice::Ask)
            .unwrap()
            .accepted
    );
    let changed = document(&db).unwrap().unwrap();
    assert_eq!(
        (changed.link, changed.scripts, changed.migration),
        (Link::Ask, false, Status::Migrated)
    );
}

#[test]
fn committed_plugin_is_read_only_and_non_link_fields_survive_explicit_change() {
    let (_dir, paths, mut db) = app();
    db.execute_batch("INSERT INTO core_document_preferences VALUES(1,1,9007199254740993,1,'plugin','conflict',1);").unwrap();
    let old = read(&db, &paths).unwrap();
    assert_eq!((old.target, old.warning), (Link::Plugin, true));
    assert_eq!(old.revision, "document:9007199254740993");
    assert!(serde_json::from_str::<Choice>(r#""plugin""#).is_err());
    assert!(serde_json::from_str::<Choice>(r#""internal""#).is_err());
    let result = save(&mut db, &paths, &old.revision, Choice::System).unwrap();
    assert_eq!(result.preference.revision, "document:9007199254740994");
    let saved = document(&db).unwrap().unwrap();
    assert!(saved.scripts);
    assert_eq!(
        (saved.link, saved.link_warning, saved.migration),
        (Link::System, false, Status::Conflict)
    );
}

#[test]
fn invalid_storage_or_triggers_never_publish_a_successful_save() {
    let (_dir, paths, mut db) = app();
    let first = read(&db, &paths).unwrap();
    db.execute_batch("CREATE TRIGGER suppress BEFORE INSERT ON core_document_link_choice BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(save(&mut db, &paths, &first.revision, Choice::System).is_err());
    assert_eq!(read(&db, &paths).unwrap(), first);
    db.execute_batch(
        "DROP TABLE core_document_link_choice;
        CREATE VIEW core_document_link_choice AS SELECT 1 AS id,1 AS revision,'system' AS target;",
    )
    .unwrap();
    assert!(read(&db, &paths).is_err());
    assert!(save(&mut db, &paths, &first.revision, Choice::System).is_err());
    assert_eq!(document(&db).unwrap(), None);
}

#[test]
fn a_backup_snapshot_keeps_the_explicit_link_choice_without_legacy_rows() {
    let (root, paths, mut db) = app();
    legacy(&db, "internal");
    let first = read(&db, &paths).unwrap();
    let saved = save(&mut db, &paths, &first.revision, Choice::System).unwrap();
    drop(db);
    let staged = root.path().join("hot-backup.db");
    fs::copy(paths.data.join("taomni.db"), &staged).unwrap();
    let snapshot = Connection::open(&staged).unwrap();
    crate::backup::legacy_browser::omit_legacy_snapshot_rows(&snapshot).unwrap();
    assert_eq!(read(&snapshot, &paths).unwrap(), saved.preference);
    assert_eq!(document(&snapshot).unwrap(), None);
}
