use super::*;
use crate::viewer::local_html_policy::{Link, Status, read};
use taomni_profile_locks::{LegacyDesktopLease, ProfileUseLease};

fn fixture() -> (tempfile::TempDir, ProfilePaths, ProfileRoot) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    let root = ProfileRoot::prepare(dir.path()).unwrap();
    let db = Connection::open(dir.path().join("taomni.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, schema_version INTEGER,
            revision INTEGER, link_target TEXT, local_html TEXT);
         INSERT INTO browser_preferences VALUES(1,1,5,'system','{\"scripts\":false}');",
    )
    .unwrap();
    (dir, paths, root)
}

fn missing() -> (Evidence<Marker>, Evidence<bool>) {
    (Evidence::Missing, Evidence::Missing)
}

fn unexpected() -> (Evidence<Marker>, Evidence<bool>) {
    panic!("the evidence callback must not run")
}

#[test]
fn first_migration_is_blocked_by_either_writer_and_releases_both_leases_after_commit() {
    let (_dir, paths, root) = fixture();
    let db = paths.data.join("taomni.db");
    let before = fs::read(&db).unwrap();
    let legacy = LegacyDesktopLease::try_acquire(&root).unwrap();
    assert!(matches!(
        initialize_quiescent_profile(&paths, unexpected),
        Err(MaintenanceError::Busy)
    ));
    drop(legacy);
    let modern = ProfileUseLease::try_acquire(&root).unwrap();
    assert!(matches!(
        initialize_quiescent_profile(&paths, unexpected),
        Err(MaintenanceError::Busy)
    ));
    drop(modern);
    assert_eq!(fs::read(&db).unwrap(), before);
    let committed = initialize_quiescent_profile(&paths, || {
        assert!(LegacyDesktopLease::try_acquire(&root).is_err());
        assert!(ProfileUseLease::try_acquire(&root).is_err());
        (
            Evidence::Value(Marker::Committed {
                owner: None,
                revision: 5,
                scripts_invalid: false,
            }),
            Evidence::Missing,
        )
    })
    .unwrap();
    assert_eq!(
        (committed.scripts, committed.link, committed.migration),
        (false, Link::System, Status::Migrated)
    );
    assert!(LegacyDesktopLease::try_acquire(&root).is_ok());
    assert!(ProfileUseLease::try_acquire(&root).is_ok());
    let browser = paths.data.join("browser");
    assert!(!browser.exists());
    fs::create_dir_all(browser.join("identities/directory.json")).unwrap();
    assert_eq!(
        initialize_quiescent_profile(&paths, unexpected).unwrap(),
        committed
    );
    assert_eq!(
        read(&Connection::open(db).unwrap()).unwrap(),
        Some(committed)
    );
}

#[test]
fn a_pending_restore_wins_without_reading_legacy_inputs_or_touching_the_database() {
    let (_dir, paths, _root) = fixture();
    let db = paths.data.join("taomni.db");
    let before = fs::read(&db).unwrap();
    for marker in [JOURNAL_FILE, RESTORE_INTENT_FILE] {
        let path = paths.data.join(marker);
        fs::write(&path, b"pending").unwrap();
        assert!(matches!(
            initialize_quiescent_profile(&paths, unexpected),
            Err(MaintenanceError::RecoveryPending)
        ));
        assert_eq!(fs::read(&path).unwrap(), b"pending");
        assert_eq!(fs::read(&db).unwrap(), before);
        fs::remove_file(&path).unwrap();
    }
    assert_eq!(
        initialize_quiescent_profile(&paths, missing)
            .unwrap()
            .revision,
        1
    );
}

#[test]
fn unreadable_evidence_rolls_back_and_can_be_retried_with_the_same_source() {
    let (_dir, paths, root) = fixture();
    let result = initialize_quiescent_profile(&paths, || (Evidence::Unreadable, Evidence::Missing));
    assert!(matches!(
        result,
        Err(MaintenanceError::Initialize(
            InitializeError::LegacyUnreadable
        ))
    ));
    let db = Connection::open(root.path().join("taomni.db")).unwrap();
    assert_eq!(read(&db).unwrap(), None);
    drop(db);
    assert!(LegacyDesktopLease::try_acquire(&root).is_ok());
    assert!(ProfileUseLease::try_acquire(&root).is_ok());
    let saved = initialize_quiescent_profile(&paths, || (Evidence::Missing, Evidence::Value(true)))
        .unwrap();
    assert_eq!(saved.migration, Status::Conflict);
    assert!(!saved.scripts);
    assert_eq!(
        initialize_quiescent_profile(&paths, unexpected).unwrap(),
        saved
    );
}

#[test]
fn only_a_standalone_main_database_in_the_application_profile_is_eligible() {
    let (_dir, mut paths, _) = fixture();
    paths.browser_partition = Some(paths.data.join("browser/identities/fixture"));
    assert!(matches!(
        initialize_quiescent_profile(&paths, unexpected),
        Err(MaintenanceError::Unavailable)
    ));
    paths.browser_partition = None;
    let file = paths.data.join("taomni.db");
    let alias = paths.data.join("alias.db");
    fs::hard_link(&file, &alias).unwrap();
    let before = fs::read(&alias).unwrap();
    assert!(matches!(
        initialize_quiescent_profile(&paths, unexpected),
        Err(MaintenanceError::Unavailable)
    ));
    assert_eq!(fs::read(&alias).unwrap(), before);
    fs::remove_file(&file).unwrap();
    assert!(matches!(
        initialize_quiescent_profile(&paths, unexpected),
        Err(MaintenanceError::Unavailable)
    ));
    assert!(
        !file.exists(),
        "early maintenance must never create an empty app database"
    );
    assert_eq!(fs::read(&alias).unwrap(), before);
}
