use super::*;
use crate::{
    backup::restore::RESTORE_INTENT_FILE,
    runtime::generation,
    viewer::local_html_policy::{Link, script_choice},
};
use serde_json::json;
use std::fs;
use taomni_profile_locks::{LegacyDesktopLease, ProfileRoot, ProfileUseLease};

fn fixture() -> (tempfile::TempDir, ProfilePaths, Connection, String) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    let generation = generation::current(dir.path()).unwrap().as_str().to_owned();
    let db = Connection::open(dir.path().join("taomni.db")).unwrap();
    storage::init_schema(&db).unwrap();
    (dir, paths, db, generation)
}

fn observation(scripts: bool) -> RendererInput {
    RendererInput {
        marker: Observation::Missing,
        file_open_scripts: Observation::Value(scripts),
    }
}

#[test]
fn only_the_retired_writer_composition_may_consume_observations_at_startup() {
    assert_eq!(writers(), Writers::Retired);
    let (_dir, paths, mut db, generation) = fixture();
    assert!(stage(&mut db, Writers::Legacy, &generation, observation(true)).is_err());
    assert_eq!(
        pending_status(&db, Writers::Legacy, &generation).unwrap(),
        "pending"
    );
    assert_eq!(queued(&db, &generation).unwrap(), None);
    assert_eq!(
        pending_status(&db, writers(), &generation).unwrap(),
        "needs-evidence"
    );
    stage(&mut db, writers(), &generation, observation(false)).unwrap();
    assert_eq!(activate(&paths, Writers::Legacy).unwrap(), None);
    assert_eq!(queued(&db, &generation).unwrap(), Some(observation(false)));
    assert_eq!(storage::read(&db).unwrap(), None);
    before_startup(&paths);
    let committed = storage::read(&db)
        .unwrap()
        .expect("policy committed at startup");
    assert!(!committed.scripts);
    assert_eq!(queued(&db, &generation).unwrap(), None);
    before_startup(&paths);
    assert_eq!(storage::read(&db).unwrap(), Some(committed));
}

#[test]
fn dual_leases_and_recovery_take_precedence_over_the_first_transaction() {
    let (dir, paths, mut db, generation) = fixture();
    let retired = Writers::Retired;
    assert_eq!(
        pending_status(&db, retired, &generation).unwrap(),
        "needs-evidence"
    );
    stage(&mut db, retired, &generation, observation(false)).unwrap();
    assert_eq!(pending_status(&db, retired, &generation).unwrap(), "staged");
    let root = ProfileRoot::prepare(dir.path()).unwrap();
    let legacy = LegacyDesktopLease::try_acquire(&root).unwrap();
    assert!(matches!(
        activate(&paths, retired),
        Err(MaintenanceError::Busy)
    ));
    drop(legacy);
    let shared = ProfileUseLease::try_acquire(&root).unwrap();
    assert!(matches!(
        activate(&paths, retired),
        Err(MaintenanceError::Busy)
    ));
    drop(shared);
    let marker = dir.path().join(RESTORE_INTENT_FILE);
    fs::write(&marker, b"pending").unwrap();
    assert!(matches!(
        activate(&paths, retired),
        Err(MaintenanceError::RecoveryPending)
    ));
    assert_eq!(storage::read(&db).unwrap(), None);
    assert_eq!(queued(&db, &generation).unwrap(), Some(observation(false)));
    fs::remove_file(marker).unwrap();
    let policy = activate(&paths, retired).unwrap().unwrap();
    assert!(!policy.scripts);
    assert_eq!(policy.migration, Status::Migrated);
    assert_eq!(queued(&db, &generation).unwrap(), None);
    stage(&mut db, retired, &generation, observation(true)).unwrap();
    assert_eq!(queued(&db, &generation).unwrap(), None);
    assert_eq!(activate(&paths, retired).unwrap(), Some(policy));
}

#[test]
fn a_restored_generation_cannot_inherit_the_old_queued_observation() {
    let (dir, paths, mut db, original) = fixture();
    let retired = Writers::Retired;
    stage(&mut db, retired, &original, observation(true)).unwrap();
    let next = generation::begin_restore(dir.path()).unwrap();
    assert_ne!(next.as_str(), original);
    assert_eq!(activate(&paths, retired).unwrap(), None);
    assert_eq!(storage::read(&db).unwrap(), None);
    stage(&mut db, retired, next.as_str(), observation(false)).unwrap();
    assert!(!activate(&paths, retired).unwrap().unwrap().scripts);
    assert_eq!(queued(&db, next.as_str()).unwrap(), None);
}

#[test]
fn legacy_marker_is_bound_to_the_database_and_no_other_preferences_are_accepted() {
    let (_dir, paths, mut db, generation) = fixture();
    let committed = json!({"kind":"value","value":{
        "kind":"committed","revision":4,"scriptsInvalid":false
    }});
    let wire = json!({"marker":committed,"fileOpenScripts":{"kind":"missing"}});
    let input: RendererInput = serde_json::from_value(wire.clone()).unwrap();
    assert!(input.validate().is_ok());
    for key in [
        "network",
        "proxy",
        "path",
        "generation",
        "cookie",
        "credentials",
    ] {
        let mut other = wire.clone();
        other[key] = json!("foreign");
        assert!(serde_json::from_value::<RendererInput>(other).is_err());
        let mut other = wire.clone();
        other["marker"]["value"][key] = json!("foreign");
        assert!(serde_json::from_value::<RendererInput>(other).is_err());
    }
    let mut invalid = input.clone();
    invalid.file_open_scripts = Observation::Value(true);
    assert!(invalid.validate().is_err());
    for owner in ["", "../owner", "owner/path", "profile owner"] {
        let mut other = wire.clone();
        other["marker"]["value"]["owner"] = json!(owner);
        assert!(
            serde_json::from_value::<RendererInput>(other)
                .unwrap()
                .validate()
                .is_err()
        );
    }
    let mut unavailable = observation(true);
    unavailable.marker = Observation::Unreadable;
    assert!(stage(&mut db, Writers::Retired, &generation, unavailable).is_err());
    assert_eq!(queued(&db, &generation).unwrap(), None);
    db.execute_batch(
        "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
         revision INTEGER, link_target TEXT, local_html TEXT);
         INSERT INTO browser_preferences VALUES(1,1,4,'system','{\"scripts\":false}');",
    )
    .unwrap();
    stage(&mut db, Writers::Retired, &generation, input).unwrap();
    let row = activate(&paths, Writers::Retired).unwrap().unwrap();
    assert_eq!(
        (row.scripts, row.link, row.migration),
        (false, Link::System, Status::Migrated)
    );
}

#[test]
fn failed_consumption_rolls_back_all_choices_without_overwriting_the_first_evidence() {
    let (_dir, paths, mut db, generation) = fixture();
    let retired = Writers::Retired;
    stage(&mut db, retired, &generation, observation(true)).unwrap();
    stage(&mut db, retired, &generation, observation(false)).unwrap();
    let (_, selected) = script_choice::save(&mut db, "pending:0", false).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_consumption BEFORE DELETE ON core_document_upgrade_input
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert!(activate(&paths, retired).is_err());
    assert_eq!(storage::read(&db).unwrap(), None);
    assert_eq!(queued(&db, &generation).unwrap(), Some(observation(true)));
    assert_eq!(script_choice::read(&db).unwrap(), selected);
    db.execute_batch("DROP TRIGGER no_consumption").unwrap();
    let policy = activate(&paths, retired).unwrap().unwrap();
    assert!(!policy.scripts);
    assert_eq!(policy.revision, 2);
    assert_eq!(queued(&db, &generation).unwrap(), None);
}

#[test]
fn a_damaged_temporary_copy_requires_a_fresh_observation_before_startup_can_commit() {
    for payload in [
        b"broken".to_vec(),
        vec![b'x'; LIMIT + 1],
        vec![0xff, 0],
        br#"{"marker":{"kind":"unreadable"},"fileOpenScripts":{"kind":"missing"}}"#.to_vec(),
        br#"{"marker":{"kind":"missing"},"fileOpenScripts":{"kind":"value","value":true},"unexpected":true}"#.to_vec(),
    ] {
        let (_dir, paths, mut db, generation) = fixture();
        let gate = Writers::Retired;
        stage(&mut db, gate, &generation, observation(true)).unwrap();
        let selected = script_choice::save(&mut db, "pending:0", false).unwrap().1;
        db.execute(
            "UPDATE main.core_document_upgrade_input SET payload=CAST(?1 AS TEXT)",
            [&payload],
        )
        .unwrap();
        let before = db.total_changes();
        assert!(activate(&paths, gate).unwrap().is_none());
        assert_eq!(storage::read(&db).unwrap(), None);
        assert_eq!(script_choice::read(&db).unwrap(), selected);
        assert_eq!(pending_status(&db, Writers::Legacy, &generation).unwrap(), "pending");
        assert_eq!(pending_status(&db, gate, &generation).unwrap(), "needs-evidence");
        assert_eq!(db.total_changes(), before);
        assert_eq!(
            db.query_row(
                "SELECT CAST(payload AS BLOB) FROM main.core_document_upgrade_input",
                [],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .unwrap(),
            payload
        );
        stage(&mut db, gate, &generation, observation(true)).unwrap();
        assert_eq!(queued(&db, &generation).unwrap(), Some(observation(true)));
        let policy = activate(&paths, gate).unwrap().unwrap();
        assert!(!policy.scripts);
        assert_eq!(policy.revision, 2);
        assert_eq!(queued(&db, &generation).unwrap(), None);
    }
}

#[test]
fn a_malformed_staging_table_never_gets_repaired_as_a_bad_temporary_payload() {
    let (_dir, paths, mut db, generation) = fixture();
    db.execute_batch(
        "DROP TABLE main.core_document_upgrade_input;
         CREATE TABLE main.core_document_upgrade_input (
           id INTEGER PRIMARY KEY, generation TEXT NOT NULL, payload TEXT NOT NULL, extra TEXT
         );
         INSERT INTO main.core_document_upgrade_input VALUES(1,'old','bad','untouched');",
    )
    .unwrap();
    let before = db.total_changes();
    assert!(activate(&paths, Writers::Retired).is_err());
    assert!(stage(&mut db, Writers::Retired, &generation, observation(false)).is_err());
    assert_eq!(db.total_changes(), before);
    assert_eq!(storage::read(&db).unwrap(), None);
}

#[test]
fn wipe_only_staged_legacy_input_from_the_backup_and_keep_core_choices() {
    let (_dir, _paths, mut db, generation) = fixture();
    stage(&mut db, Writers::Retired, &generation, observation(true)).unwrap();
    let (_, selected) = script_choice::save(&mut db, "pending:0", false).unwrap();
    let mut copy = Connection::open_in_memory().unwrap();
    {
        let backup = rusqlite::backup::Backup::new(&db, &mut copy).unwrap();
        backup.step(-1).unwrap();
    }
    crate::backup::legacy_browser::omit_legacy_snapshot_rows(&copy).unwrap();
    assert_eq!(queued(&copy, &generation).unwrap(), None);
    assert_eq!(script_choice::read(&copy).unwrap(), selected);
    assert_eq!(queued(&db, &generation).unwrap(), Some(observation(true)));
}
