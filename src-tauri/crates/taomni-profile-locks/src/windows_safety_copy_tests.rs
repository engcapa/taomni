use super::*;

#[test]
#[ignore = "Hosted Windows NTFS safety copy, real SID, ACL and sharing checks"]
fn native_agent_safety_copy_pins_offline_ownership_membership_and_staged_intent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    create_sqlite_directory(&profile).unwrap();
    for marker in ["taomni.db", "notes.db", "vault.db", ".profile-use.lock"] {
        write_private_atomic(&profile.join(marker), b"offline", false).unwrap();
    }
    let id = LogonIdentity::current().unwrap();
    let shared_dir = id.sqlite_directory_sddl() + "(A;;GR;;;WD)";
    let shared_file = id.private_file_sddl() + "(A;;GR;;;WD)";
    let base = profile.join("backups");
    let copy = base.join("pre_restore_safety_copy");
    let database = copy.join("orchestration.db");
    let journal = profile.join("restore_journal.json");
    let intent = profile.join("restore_intent.json");
    let pending = profile.join(".pending_restore");
    let snapshot = || {
        let mut got = None;
        assert!(
            !review_safety_copy_acl(&profile, |report, proof| {
                got = Some((report, proof.to_vec()));
                false
            })
            .unwrap()
        );
        got.unwrap()
    };
    let deny =
        || assert!(review_safety_copy_acl(&profile, |_, _| panic!("unsafe preview")).is_err());
    let (absent, _) = snapshot();
    assert!(!absent.changes());
    assert!(!base.exists());
    create_directory_with_descriptor(&base, &shared_dir).unwrap();
    assert!(snapshot().0.change_backups_directory);
    assert!(!copy.exists());
    create_directory_with_descriptor(&copy, &shared_dir).unwrap();
    let holder = ProfileDirectory::open(&copy, true).unwrap();
    file_with_acl(&holder, "orchestration.db-wal", &shared_file, b"old WAL");
    deny();
    file_with_acl(&holder, "orchestration.db", &shared_file, b"old agent");
    file_with_acl(&holder, "other.db", &shared_file, b"other data");
    drop(holder);
    let (before, stale) = snapshot();
    assert_eq!(
        before.change_files,
        ["orchestration.db", "orchestration.db-wal"]
    );
    assert!(before.change_backups_directory && before.change_safety_directory);
    assert!(!before.live_database && !before.staged_intent);
    let hardlink = temp.path().join("alias");
    std::fs::hard_link(&database, &hardlink).unwrap();
    deny();
    std::fs::remove_file(hardlink).unwrap();
    for name in [
        database.clone(),
        profile.join("vault.db"),
        profile.join(".profile-use.lock"),
    ] {
        let held = File::open(name).unwrap();
        deny();
        drop(held);
    }
    let rejected = copy.join("orchestration.db-shm");
    file_with_acl(
        &ProfileDirectory::open(&copy, true).unwrap(),
        "orchestration.db-shm",
        &(id.private_file_sddl() + "(A;;GW;;;WD)"),
        b"writable",
    );
    deny();
    std::fs::remove_file(&rejected).unwrap();
    assert!(
        review_safety_copy_acl(&profile, |_, _| {
            std::fs::write(&rejected, b"late member").unwrap();
            true
        })
        .is_err()
    );
    std::fs::remove_file(rejected).unwrap();
    assert!(read_private(&database, 128).is_err());
    assert!(PrivateSqliteDirectory::open(&base).is_err());
    create_sqlite_directory(&pending).unwrap();
    deny();
    write_private_atomic(&intent, b"existing intent", false).unwrap();
    assert!(snapshot().0.staged_intent);
    assert!(!review_safety_copy_acl(&profile, |_, fresh| fresh == stale).unwrap());
    write_private_atomic(&journal, b"partial restore", false).unwrap();
    deny();
    assert_eq!(read_private(&journal, 128).unwrap(), b"partial restore");
    std::fs::remove_file(&journal).unwrap();
    let (_, old) = snapshot();
    std::fs::write(&database, b"replaced agent data").unwrap();
    assert!(!review_safety_copy_acl(&profile, |_, fresh| fresh == old).unwrap());
    assert!(read_private(&database, 128).is_err());
    let (_, current) = snapshot();
    assert!(review_safety_copy_acl(&profile, |_, fresh| fresh == current).unwrap());
    assert!(!snapshot().0.changes());
    assert!(PrivateSqliteDirectory::open(&base).is_ok());
    let verified = PrivateSqliteDirectory::open(&copy).unwrap();
    assert!(verified.member_exists("orchestration.db").unwrap());
    assert!(verified.member_exists("orchestration.db-wal").unwrap());
    assert_eq!(
        read_private(&database, 128).unwrap(),
        b"replaced agent data"
    );
    assert_eq!(
        read_private(&copy.join("orchestration.db-wal"), 128).unwrap(),
        b"old WAL"
    );
    assert_eq!(read_private(&intent, 128).unwrap(), b"existing intent");
    assert!(pending.is_dir());
    assert!(!journal.exists());
    assert!(!profile.join("orchestration.db").exists());
    assert!(read_private(&copy.join("other.db"), 128).is_err());
    assert_eq!(std::fs::read(copy.join("other.db")).unwrap(), b"other data");
}
