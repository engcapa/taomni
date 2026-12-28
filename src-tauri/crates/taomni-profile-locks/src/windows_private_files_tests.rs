use super::*;

fn owned_root() -> (tempfile::TempDir, std::path::PathBuf) {
    let disposable = tempfile::tempdir().unwrap();
    let profile = disposable.path().join("profile");
    create_private_directory(&profile).unwrap();
    (disposable, profile)
}

fn file_with_acl(root: &ProfileDirectory, name: &str, sddl: &str, bytes: &[u8]) {
    let descriptor = Descriptor::from_sddl(sddl).unwrap();
    let mut file = root
        .open_child(
            name,
            READ | WRITE | DELETE,
            SHARE_READ,
            CREATE,
            Some(&descriptor),
        )
        .unwrap();
    file.write_all(bytes).unwrap();
    file.sync_all().unwrap();
}

#[test]
fn private_leaf_names_reject_devices_streams_paths_and_trailing_aliases() {
    for invalid in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "record:stream",
        "record.",
        "record ",
        "CON",
        "COM1.txt",
        "lpt9",
        "NUL.json",
    ] {
        assert!(validate_name(invalid).is_err(), "{invalid}");
    }
    assert!(validate_name("orchestration.discovery.json").is_ok());
    assert!(validate_name(".taomni-private-12-123-1.tmp").is_ok());
}

#[test]
#[ignore = "hosted Windows only: real file owner/DACL, handle-relative rename and deletion"]
fn native_private_discovery_file_protects_create_read_replace_and_remove() {
    let (_disposable, profile) = owned_root();
    let record = profile.join("orchestration.discovery.json");
    write_private_atomic(&record, b"first", true).unwrap();
    assert_eq!(read_private(&record, 10).unwrap(), b"first");
    assert!(read_private(&record, 4).is_err());
    assert!(write_private_atomic(&record, b"no-overwrite", false).is_err());
    assert_eq!(read_private(&record, 10).unwrap(), b"first");
    write_private_atomic(&record, b"second", true).unwrap();
    assert_eq!(read_private(&record, 10).unwrap(), b"second");
    assert!(!remove_private_if(&record, 10, |bytes| bytes == b"first").unwrap());
    assert!(remove_private_if(&record, 10, |bytes| bytes == b"second").unwrap());
    assert!(!record.exists());
    assert!(!remove_private_if(&record, 10, |_| true).unwrap());
    assert_eq!(std::fs::read_dir(&profile).unwrap().count(), 0);
}

#[test]
#[ignore = "hosted Windows only: actual broader ACL, hardlink/reparse and directory ACL rejection"]
fn native_discovery_rejects_broad_acl_links_and_untrusted_profile_without_touching_objects() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let (disposable, profile) = owned_root();
    let identity = LogonIdentity::current().unwrap();
    let private_sddl = identity.private_file_sddl();
    let root = ProfileDirectory::open(&profile, true).unwrap();
    let legacy_read = private_sddl.clone() + "(A;;GR;;;WD)";
    let legacy_write = private_sddl.clone() + "(A;;GW;;;WD)";
    let record = profile.join("orchestration.discovery.json");
    file_with_acl(
        &root,
        "orchestration.discovery.json",
        &legacy_read,
        b"old-read-only",
    );
    // Even a legacy file with read-only unrelated trustees is not a private
    // routing record. Core may replace it because no unrelated trustee can
    // mutate it, but CLI cannot use it as discovery before that replacement.
    assert!(read_private(&record, 128).is_err());
    write_private_atomic(&record, b"private", true).unwrap();
    assert_eq!(read_private(&record, 128).unwrap(), b"private");
    assert!(remove_private_if(&record, 128, |_| true).unwrap());
    file_with_acl(
        &root,
        "orchestration.discovery.json",
        &legacy_write,
        b"old-writable",
    );
    assert!(read_private(&record, 128).is_err());
    assert!(write_private_atomic(&record, b"must-not-replace", true).is_err());
    assert!(remove_private_if(&record, 128, |_| true).is_err());
    assert_eq!(std::fs::read(&record).unwrap(), b"old-writable");
    std::fs::remove_file(&record).unwrap();

    write_private_atomic(&record, b"private", true).unwrap();
    let alias = profile.join("hardlink.json");
    std::fs::hard_link(&record, &alias).unwrap();
    assert!(read_private(&record, 128).is_err());
    assert!(write_private_atomic(&record, b"must-not-replace", true).is_err());
    assert!(remove_private_if(&record, 128, |_| true).is_err());
    assert_eq!(std::fs::read(&alias).unwrap(), b"private");
    std::fs::remove_file(&alias).unwrap();
    let link = profile.join("reparse.json");
    symlink_file(&record, &link).unwrap();
    assert!(read_private(&link, 128).is_err());
    assert!(write_private_atomic(&link, b"must-not-replace", true).is_err());
    assert!(remove_private_if(&link, 128, |_| true).is_err());
    assert_eq!(read_private(&record, 128).unwrap(), b"private");
    std::fs::remove_file(&link).unwrap();
    let root_link = disposable.path().join("profile-link");
    symlink_dir(&profile, &root_link).unwrap();
    assert!(read_private(&root_link.join("orchestration.discovery.json"), 128).is_err());
    assert!(
        write_private_atomic(
            &root_link.join("orchestration.discovery.json"),
            b"must-not-replace",
            true
        )
        .is_err()
    );
    std::fs::remove_dir(&root_link).unwrap();
    assert_eq!(read_private(&record, 128).unwrap(), b"private");
    drop(root);

    let unsafe_root = disposable.path().join("unsafe-profile");
    create_directory_with_descriptor(&unsafe_root, &legacy_write).unwrap();
    assert!(
        write_private_atomic(
            &unsafe_root.join("discovery.json"),
            b"must-not-publish",
            true
        )
        .is_err()
    );
    assert_eq!(std::fs::read_dir(&unsafe_root).unwrap().count(), 0);
    // Explicitly unprotected but otherwise owner-only child must verify its
    // actual inheritance parent, not trust a favorable snapshot alone.
    let inherited_sddl = private_sddl.replace("D:P", "D:");
    let unsafe_child = unsafe_root.join("unprotected-child");
    create_directory_with_descriptor(&unsafe_child, &inherited_sddl).unwrap();
    let child_handle = open_directory(&unsafe_child, false).unwrap();
    assert_eq!(
        identity.verified_profile_acl(child_handle.as_handle()),
        Some(false)
    );
    assert!(
        write_private_atomic(
            &unsafe_child.join("discovery.json"),
            b"must-not-publish",
            true
        )
        .is_err()
    );
    assert_eq!(std::fs::read_dir(&unsafe_child).unwrap().count(), 0);
    let safe_child = profile.join("unprotected-child");
    create_directory_with_descriptor(&safe_child, &inherited_sddl).unwrap();
    let safe_handle = open_directory(&safe_child, false).unwrap();
    assert_eq!(
        identity.verified_profile_acl(safe_handle.as_handle()),
        Some(false)
    );
    write_private_atomic(&safe_child.join("discovery.json"), b"trusted-parent", true).unwrap();
    assert_eq!(
        read_private(&safe_child.join("discovery.json"), 128).unwrap(),
        b"trusted-parent"
    );
    let readonly_trust = disposable.path().join("legacy-profile");
    create_directory_with_descriptor(&readonly_trust, &legacy_read).unwrap();
    let safe_legacy_record = readonly_trust.join("discovery.json");
    write_private_atomic(&safe_legacy_record, b"protected", true).unwrap();
    assert_eq!(
        read_private(&safe_legacy_record, 128).unwrap(),
        b"protected"
    );
}

#[test]
#[ignore = "hosted Windows only: actual SQLite inheritance, linked and shared legacy files"]
fn native_private_database_rejects_unsafe_files_without_changing_existing_data() {
    let (temp, non_inheriting) = owned_root();
    assert!(PrivateSqlite::open(&non_inheriting.join("test.db"), true).is_err());
    assert!(!non_inheriting.join("test.db").exists());
    let profile = temp.path().join("sqlite");
    create_sqlite_directory(&profile).unwrap();
    let root = ProfileDirectory::open(&profile, true).unwrap();
    let broad = root.identity.private_file_sddl() + "(A;;GR;;;WD)";
    let lock = profile.join("orchestration.writer.lock");
    file_with_acl(&root, "orchestration.writer.lock", &broad, b"old");
    assert!(PrivateWriter::open(&lock).is_err());
    assert_eq!(std::fs::read(&lock).unwrap(), b"old");
    std::fs::remove_file(&lock).unwrap();
    let writer = PrivateWriter::open(&lock).unwrap();
    assert!(std::fs::rename(&lock, profile.join("moved")).is_err());
    writer.verify().unwrap();
    let db = profile.join("test.db");
    file_with_acl(&root, "test.db", &broad, b"old");
    assert!(PrivateSqlite::open(&db, false).is_err());
    assert!(PrivateSqlite::open(&db, true).is_err());
    assert_eq!(std::fs::read(&db).unwrap(), b"old");
    std::fs::remove_file(&db).unwrap();
    let guard = PrivateSqlite::open(&db, true).unwrap();
    assert!(std::fs::rename(&db, profile.join("moved")).is_err());
    for name in ["test.db-wal", "test.db-shm", "test.db-journal"] {
        file_with_acl(&root, name, &broad, b"preserve");
        let sidecar = profile.join(name);
        assert!(guard.verify().is_err());
        assert!(PrivateSqlite::open(&db, false).is_err());
        assert_eq!(std::fs::read(&sidecar).unwrap(), b"preserve");
        std::fs::remove_file(&sidecar).unwrap();
        std::fs::write(profile.join("other"), b"untouched").unwrap();
        std::fs::hard_link(profile.join("other"), &sidecar).unwrap();
        assert!(guard.verify().is_err());
        assert!(writer.verify().is_ok());
        std::fs::remove_file(&sidecar).unwrap();
        guard.verify().unwrap();
    }
}

#[test]
#[ignore = "hosted Windows only: handle-pinned ACL migration and interrupted recovery"]
fn native_profile_privacy_migrates_read_sharing_only_after_review() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("legacy");
    create_sqlite_directory(&profile).unwrap();
    let root = ProfileDirectory::open(&profile, true).unwrap();
    let broad = root.identity.private_file_sddl() + "(A;;GR;;;WD)";
    let db = profile.join("orchestration.db");
    file_with_acl(&root, "orchestration.db", &broad, b"legacy");
    let mut original = Vec::new();
    assert!(
        !review_orchestration_acl(&profile, |names, proof| {
            assert_eq!(names, ["orchestration.db"]);
            original = proof.to_vec();
            false
        })
        .unwrap()
    );
    assert!(PrivateSqlite::open(&db, false).is_err());
    let live = File::open(&db).unwrap();
    assert!(review_orchestration_acl(&profile, |_, _| panic!("busy file")).is_err());
    drop(live);
    let wal = profile.join("orchestration.db-wal");
    let writable = root.identity.private_file_sddl() + "(A;;GW;;;WD)";
    file_with_acl(&root, "orchestration.db-wal", &writable, b"unsafe");
    assert!(review_orchestration_acl(&profile, |_, _| panic!("writable WAL")).is_err());
    std::fs::remove_file(&wal).unwrap();
    std::fs::hard_link(&db, &wal).unwrap();
    assert!(review_orchestration_acl(&profile, |_, _| panic!("hard link")).is_err());
    std::fs::remove_file(&wal).unwrap();
    file_with_acl(&root, "orchestration.db-wal", &broad, b"journal");
    assert!(!review_orchestration_acl(&profile, |_, fresh| fresh == original).unwrap());
    assert!(read_private(&db, 1024).is_err());
    let mut review = Vec::new();
    assert!(
        !review_orchestration_acl(&profile, |names, proof| {
            assert_eq!(names, ["orchestration.db", "orchestration.db-wal"]);
            review = proof.to_vec();
            false
        })
        .unwrap()
    );
    assert!(review_orchestration_acl(&profile, |_, proof| proof == review).unwrap());
    assert_eq!(read_private(&db, 1024).unwrap(), b"legacy");
    assert_eq!(read_private(&wal, 1024).unwrap(), b"journal");
    PrivateSqlite::open(&db, true).unwrap().verify().unwrap();
    assert!(
        !review_orchestration_acl(&profile, |names, _| {
            assert!(names.is_empty());
            true
        })
        .unwrap()
    );
}

#[test]
#[ignore = "hosted Windows only: offline profile markers, owner DACL and private inheritance"]
fn native_profile_root_recovery_requires_explicit_scope_and_offline_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("desktop");
    let identity = LogonIdentity::current().unwrap();
    let broad = identity.sqlite_directory_sddl() + "(A;OICI;GR;;;WD)";
    create_directory_with_descriptor(&data, &broad).unwrap();
    let db = data.join("orchestration.db");
    let root = ProfileDirectory::open(&data, true).unwrap();
    let shared = identity.private_file_sddl() + "(A;;GR;;;WD)";
    file_with_acl(&root, "orchestration.db", &shared, b"agent");
    assert!(review_profile_acl(&data, true, |_, _| panic!("not a desktop profile")).is_err());
    for name in ["taomni.db", "vault.db", "notes.db"] {
        file_with_acl(&root, name, &shared, b"untouched");
    }
    assert!(review_orchestration_acl(&data, |_, _| panic!("missing scope")).is_err());
    assert!(PrivateSqlite::open(&db, false).is_err());
    let live = File::open(data.join("notes.db")).unwrap();
    assert!(review_profile_acl(&data, true, |_, _| panic!("live desktop")).is_err());
    drop(live);
    let mut review = Vec::new();
    assert!(
        !review_profile_acl(&data, true, |names, proof| {
            assert_eq!(names, [".", "orchestration.db"]);
            review = proof.to_vec();
            false
        })
        .unwrap()
    );
    assert!(
        !root
            .identity
            .verify_sqlite_acl(root.handle.as_handle(), true)
    );
    std::fs::write(data.join("notes.db"), b"updated").unwrap();
    assert!(!review_profile_acl(&data, true, |_, proof| proof == review).unwrap());
    assert!(PrivateSqlite::open(&db, false).is_err());
    assert!(
        !review_profile_acl(&data, true, |_, proof| {
            review = proof.to_vec();
            false
        })
        .unwrap()
    );
    assert!(review_profile_acl(&data, true, |_, proof| proof == review).unwrap());
    assert!(
        root.identity
            .verify_sqlite_acl(root.handle.as_handle(), true)
    );
    assert_eq!(std::fs::read(&db).unwrap(), b"agent");
    assert_eq!(std::fs::read(data.join("notes.db")).unwrap(), b"updated");
    let vault = File::open(data.join("vault.db")).unwrap();
    assert!(!root.identity.verify_sqlite_acl(vault.as_handle(), false));
    drop(vault);
    assert!(
        !review_profile_acl(&data, true, |names, _| {
            assert!(names.is_empty());
            true
        })
        .unwrap()
    );
    let sqlite = PrivateSqlite::open(&db, true).unwrap();
    std::fs::write(data.join("orchestration.db-wal"), b"wal").unwrap();
    sqlite.verify().unwrap();

    let unsafe_root = dir.path().join("writable");
    create_directory_with_descriptor(&unsafe_root, &(broad + "(A;OICI;GW;;;WD)")).unwrap();
    assert!(review_profile_acl(&unsafe_root, true, |_, _| panic!("untrusted writer")).is_err());
}
