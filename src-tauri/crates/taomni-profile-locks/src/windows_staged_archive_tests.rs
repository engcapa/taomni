//! Isolated Windows only. The checks below use actual owner SIDs and ACLs.
use super::*;
use std::fs;

fn offline(path: &Path) {
    create_sqlite_directory(path).unwrap();
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
    ] {
        write_private_atomic(&path.join(name), b"offline", false).unwrap();
    }
}

fn setup(profile: &Path) -> PathBuf {
    let identity = LogonIdentity::current().unwrap();
    let shared_dir = identity.sqlite_directory_sddl() + "(A;;GR;;;WD)";
    let shared_file = identity.private_file_sddl() + "(A;;GR;;;WD)";
    let stage = profile.join(".pending_restore");
    let db = stage.join("databases");
    create_directory_with_descriptor(&stage, &shared_dir).unwrap();
    create_directory_with_descriptor(&db, &shared_dir).unwrap();
    let parent = ProfileDirectory::open(&db, true).unwrap();
    file_with_acl(
        &parent,
        "orchestration.db",
        &shared_file,
        b"private snapshot",
    );
    file_with_acl(&parent, "other.db", &shared_file, b"keep separately");
    db.join("orchestration.db")
}

fn evidence(profile: &Path) -> (StagedArchiveReview, Vec<u8>) {
    let mut view = None;
    assert!(
        !review_staged_archive_acl(profile, |plan, snapshot| {
            view = Some((plan, snapshot.to_vec()));
            false
        })
        .unwrap()
    );
    view.unwrap()
}

fn refuse(profile: &Path) {
    assert!(review_staged_archive_acl(profile, |_, _| panic!("ineligible target")).is_err());
}

#[test]
#[ignore = "Hosted Windows staged Agent ACL, ownership and original offline guard"]
fn native_staged_archive_refuses_unsafe_parents_and_protects_one_agent_copy() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let id = LogonIdentity::current().unwrap();
    let unsafe_parent = temp.path().join("unsafe");
    let replace = id.sqlite_directory_sddl() + "(A;;0x00000040;;;WD)";
    create_directory_with_descriptor(&unsafe_parent, &replace).unwrap();
    let blocked = unsafe_parent.join("locked-child");
    offline(&blocked);
    let nested = setup(&blocked);
    refuse(&blocked);
    assert!(!staged_archive_needs_review(&blocked, 16, false).unwrap_or(false));
    assert!(read_private(&nested, 128).is_err());

    let root = temp.path().join("profile");
    offline(&root);
    refuse(&root);
    let target = setup(&root);
    let databases = target.parent().unwrap();
    let pending = databases.parent().unwrap();
    let intent = root.join("restore_intent.json");
    let journal = root.join("restore_journal.json");
    let size = fs::metadata(&target).unwrap().len();
    assert!(staged_archive_needs_review(&root, size, false).unwrap());
    assert!(!staged_archive_needs_review(&root, size + 1, false).unwrap());
    assert!(!staged_archive_needs_review(&root, size, true).unwrap_or(false));
    let (plan, initial) = evidence(&root);
    assert!(plan.live_database && !plan.staged_intent);
    assert!(plan.change_staging_directory && plan.change_databases_directory);
    assert_eq!(plan.change_files, ["orchestration.db"]);
    assert!(read_private(&target, 128).is_err());
    assert!(PrivateSqliteDirectory::open(pending).is_err());
    assert!(!intent.exists() && !journal.exists());
    let state = root.join(".profile-state.json");
    write_private_atomic(&state, b"state before", false).unwrap();
    let (_, prior_state) = evidence(&root);
    fs::write(&state, b"updated state").unwrap();
    assert!(!review_staged_archive_acl(&root, |_, proof| proof == prior_state).unwrap());
    for path in [
        state.clone(),
        target.clone(),
        root.join("notes.db"),
        root.join(".profile-use.lock"),
        root.join("orchestration.db"),
        root.join("orchestration.writer.lock"),
    ] {
        let held = File::open(&path).unwrap();
        refuse(&root);
        drop(held);
    }
    for name in [".profile-use.lock", "orchestration.writer.lock", "vault.db"] {
        let path = root.join(name);
        let other = root.join("outside");
        fs::rename(&path, &other).unwrap();
        refuse(&root);
        fs::rename(other, path).unwrap();
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = databases.join(format!("orchestration.db{suffix}"));
        write_private_atomic(&sidecar, b"auxiliary", false).unwrap();
        refuse(&root);
        assert!(!staged_archive_needs_review(&root, size, false).unwrap_or(false));
        fs::remove_file(sidecar).unwrap();
    }
    let alias = root.join("alias.db");
    fs::hard_link(&target, &alias).unwrap();
    refuse(&root);
    fs::remove_file(alias).unwrap();
    let elsewhere = root.join("old.db");
    let (_, before) = evidence(&root);
    fs::rename(&target, &elsewhere).unwrap();
    let folder = ProfileDirectory::open(databases, true).unwrap();
    file_with_acl(
        &folder,
        "orchestration.db",
        &(id.private_file_sddl() + "(A;;GW;;;WD)"),
        b"private snapshot",
    );
    refuse(&root);
    assert!(!staged_archive_needs_review(&root, size, false).unwrap_or(false));
    fs::remove_file(&target).unwrap();
    file_with_acl(
        &folder,
        "orchestration.db",
        &(id.private_file_sddl() + "(A;;GR;;;WD)"),
        b"private snapshot",
    );
    drop(folder);
    assert!(!review_staged_archive_acl(&root, |_, proof| proof == before).unwrap());
    assert!(read_private(&target, 128).is_err());
    let sidecar = databases.join("orchestration.db-wal");
    assert!(
        review_staged_archive_acl(&root, |_, _| {
            write_private_atomic(&sidecar, b"late", false).unwrap();
            true
        })
        .is_err()
    );
    fs::remove_file(sidecar).unwrap();
    assert!(read_private(&target, 128).is_err());
    write_private_atomic(&intent, b"original intent", false).unwrap();
    assert!(evidence(&root).0.staged_intent);
    assert!(staged_archive_needs_review(&root, size, true).unwrap());
    assert!(!review_staged_archive_acl(&root, |_, proof| proof == initial).unwrap());
    write_private_atomic(&journal, b"keep journal", false).unwrap();
    refuse(&root);
    assert_eq!(fs::read(&journal).unwrap(), b"keep journal");
    fs::remove_file(&journal).unwrap();
    let (_, fresh) = evidence(&root);
    assert!(review_staged_archive_acl(&root, |_, proof| proof == fresh).unwrap());
    let (complete, _) = evidence(&root);
    assert!(!complete.changes());
    assert!(complete.staged_intent);
    assert!(!staged_archive_needs_review(&root, size, true).unwrap());
    assert!(PrivateSqliteDirectory::open(pending).is_ok());
    assert!(PrivateSqliteDirectory::open(databases).is_ok());
    assert_eq!(read_private(&target, 128).unwrap(), b"private snapshot");
    assert_eq!(read_private(&intent, 128).unwrap(), b"original intent");
    assert_eq!(
        read_private(&root.join("orchestration.db"), 128).unwrap(),
        b"offline"
    );
    assert!(read_private(&databases.join("other.db"), 128).is_err());
    assert_eq!(
        fs::read(databases.join("other.db")).unwrap(),
        b"keep separately"
    );
    assert!(read_private(&elsewhere, 128).is_err());
    assert!(!journal.exists());
    assert_eq!(read_private(&state, 128).unwrap(), b"updated state");
    assert!(!root.join("backups").exists());
}
