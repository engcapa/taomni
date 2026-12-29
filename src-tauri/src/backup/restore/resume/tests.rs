use super::*;
use crate::backup::manifest::bytes_sha256;
use std::{fs, io::Write};

fn inventory_fixture() -> (tempfile::TempDir, std::path::PathBuf, BackupManifest) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("profile");
    Directory::create(&root).unwrap();
    let pending = root.join(PENDING_RESTORE_DIR);
    Directory::create(&pending).unwrap();
    let mut manifest = BackupManifest::new("test".into(), "core".into(), false);
    for (name, bytes) in [
        (agent::ARCHIVE, b"core database".as_slice()),
        ("databases/notes.db", b"notes"),
        ("attachments/mail/sample.txt", b"fixture"),
    ] {
        create_private(&pending, &pending.join(name))
            .unwrap()
            .write_all(bytes)
            .unwrap();
        manifest.add_file(name.into(), bytes_sha256(bytes), bytes.len() as u64);
    }
    (dir, root, manifest)
}

#[test]
fn r396_complete_inventory_binds_nested_objects_and_empty_directories_are_not_invisible() {
    let (_tmp, profile, m) = inventory_fixture();
    let saved = discover(&profile, &m).unwrap().unwrap();
    assert_eq!(saved.offer.files, 3);
    assert_eq!(saved.offer.bytes, "25");
    let pending = profile.join(PENDING_RESTORE_DIR);
    let nested = pending.join("attachments/mail/sample.txt");
    assert!(create_private(&pending, &nested).is_err());
    assert_eq!(fs::read(&nested).unwrap(), b"fixture");
    let extra = pending.join("attachments/empty");
    Directory::create(&extra).unwrap();
    assert!(discover(&profile, &m).is_err());
    assert!(extra.exists());
    fs::remove_dir(extra).unwrap();
    fs::write(&nested, b"altered").unwrap();
    assert!(discover(&profile, &m).is_err());
}

#[test]
fn r396_inventory_rejects_duplicate_names_oversized_members_and_non_relative_paths() {
    let (_tmp, profile, m) = inventory_fixture();
    for entry in [
        "../x",
        "/abs",
        "x//y",
        "x/./a",
        "a:b",
        "mixed\\path",
        "databases/NOTES.db",
        "databases",
        "databases/notes.db",
    ] {
        let mut invalid = m.clone();
        invalid.add_file(entry.into(), bytes_sha256(b"x"), 1);
        assert!(discover(&profile, &invalid).is_err(), "{entry}");
    }
    let mut oversized = m.clone();
    oversized.files[1].size_bytes = u64::MAX;
    assert!(discover(&profile, &oversized).is_err());
    assert!(discover(&profile, &m).unwrap().is_some());
    assert!(!profile.join(RESTORE_INTENT_FILE).exists());
}

#[test]
fn r396_legacy_intents_keep_their_wire_shape_and_new_stamp_must_match_at_startup() {
    let (_tmp, profile, manifest) = inventory_fixture();
    let mut legacy = RestoreIntent {
        manifest,
        staged_at: 1,
        resumed_staging: None,
    };
    let wire = serde_json::to_string(&legacy).unwrap();
    assert!(!wire.contains("resumed_staging"));
    let decoded: RestoreIntent = serde_json::from_str(&wire).unwrap();
    verify_on_restart(&profile, &decoded).unwrap();
    legacy.resumed_staging = Some("0".repeat(64));
    assert!(verify_on_restart(&profile, &legacy).is_err());
}

#[test]
fn r491_only_a_complete_fixed_archive_member_can_request_windows_acl_guidance() {
    let (_tmp, _profile, manifest) = inventory_fixture();
    let code = inventory::denial(&manifest, |n| n == 13);
    assert_eq!(code, "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED");
    assert_eq!(inventory::denial(&manifest, |n| n == 12), FAILED);
    assert_eq!(inventory::denial(&manifest, |_| false), FAILED);
    for name in [
        "databases/ORCHESTRATION.db",
        "databases/orchestration.db-wal",
        "databases/orchestration.db-shm",
        "databases/orchestration.db-JOURNAL",
        "databases",
        "../elsewhere",
        "/x",
        "x:y",
        "databases/./extra.db",
    ] {
        let mut invalid = manifest.clone();
        invalid.add_file(name.into(), bytes_sha256(b"change"), 6);
        assert_eq!(
            inventory::denial(&invalid, |_| panic!(
                "unexpected permission hint for {name}"
            )),
            FAILED
        );
    }
}

#[test]
fn r491_permissions_cannot_replace_the_archive_review_or_receipt() {
    let (_tmp, profile, manifest) = inventory_fixture();
    for size in [0, u64::MAX] {
        let mut invalid = manifest.clone();
        invalid.files[0].size_bytes = size;
        assert_eq!(
            inventory::denial(&invalid, |_| panic!("unknown size")),
            FAILED
        );
    }
    let mut invalid = manifest.clone();
    invalid.files[0].sha256 = "bad".into();
    assert_eq!(
        inventory::denial(&invalid, |_| panic!("damaged manifest")),
        FAILED
    );
    invalid.files.remove(0);
    assert_eq!(
        inventory::denial(&invalid, |_| panic!("no Agent member")),
        FAILED
    );
    let copy = profile.join(PENDING_RESTORE_DIR).join(agent::ARCHIVE);
    let original = fs::read(&copy).unwrap();
    fs::write(&copy, b"fake database").unwrap();
    assert!(discover(&profile, &manifest).is_err());
    assert_eq!(fs::read(&copy).unwrap(), b"fake database");
    assert!(!profile.join(RESTORE_INTENT_FILE).exists());
    fs::write(&copy, original).unwrap();
    let staged = discover(&profile, &manifest).unwrap().unwrap();
    assert!(
        staged
            .publish(&profile, manifest, "no-consent", || Ok(()))
            .is_err()
    );
    assert!(!profile.join(RESTORE_INTENT_FILE).exists());
}
