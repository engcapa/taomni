use super::*;
use crate::backup::manifest::{BackupManifest, bytes_sha256};
use crate::orchestration::store::{OrchestrationStore, snapshot::DATABASE};
use std::fs;
use std::io::Write;

#[cfg(windows)]
#[path = "journal_member_tests.rs"]
mod journal_member;

#[cfg(windows)]
#[path = "previous_rotation_tests.rs"]
mod previous_rotation;

#[path = "committed_stage_tests.rs"]
mod committed_stage_tests;

#[path = "rotation_evidence_tests.rs"]
mod rotation_evidence;

#[path = "restart_evidence_tests.rs"]
mod restart_evidence;

fn root() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("private");
    Directory::create(&path).unwrap();
    (temp, path)
}

fn write(path: &Path, content: &[u8]) {
    let folder = Directory::open(path.parent().unwrap()).unwrap();
    let mut file = folder.create_file(path).unwrap();
    file.write_all(content).unwrap();
    file.sync_all().unwrap();
}

fn manifest(bytes: &[u8]) -> BackupManifest {
    let mut m = BackupManifest::new("unit".into(), "full".into(), false);
    m.add_file(
        agent::ARCHIVE.into(),
        bytes_sha256(bytes),
        bytes.len() as u64,
    );
    m
}

fn backup_set(root: &Path) -> (RestoreJournal, PathBuf, PathBuf) {
    let backups = root.join("backups");
    Directory::create(&backups).unwrap();
    let rolling = backups.join("pre_restore_safety_copy");
    let folder = Directory::create(&rolling).unwrap();
    let safety = backups.join(format!("restore-{}", uuid::Uuid::new_v4()));
    Directory::create(&safety).unwrap();
    write(&rolling.join(DATABASE), b"previous backup");
    write(&rolling.join(MEMBERS[1]), b"previous WAL");
    write(&rolling.join(MEMBERS[2]), b"previous SHM");
    let rotation = agent_copies::Rotation::capture(&safety, &rolling, &folder).unwrap();
    let mut entries = Vec::new();
    for (i, name) in MEMBERS.iter().enumerate() {
        let saved = safety.join(i.to_string());
        // The next compatibility copy has only the primary and journal.
        let contents = match i {
            0 => Some(b"live backup".as_slice()),
            3 => Some(b"live journal".as_slice()),
            _ => None,
        };
        if let Some(bytes) = contents {
            write(&saved, bytes);
        }
        entries.push(RollbackEntry {
            path: root.join(name),
            saved,
            existed: contents.is_some(),
            saved_sha256: contents.map(bytes_sha256),
        });
    }
    (
        RestoreJournal {
            staged_objects_v1: None,
            entries,
            committed: true,
            agent_copies: Some(rotation),
            plugin_owners: vec![],
            profile_generation: None,
        },
        rolling,
        safety,
    )
}

#[test]
fn r217_agent_snapshot_rejects_changed_bytes_size_sidecars_and_multiple_entries_before_publish() {
    let (_temp, profile) = root();
    let src = profile.join("pending");
    Directory::create(&src).unwrap();
    let file = src.join(DATABASE);
    let live = profile.join(DATABASE);
    write(&file, b"new");
    write(&live, b"old");
    for mut m in [manifest(b"bad"), manifest(b"longer"), manifest(b"new")] {
        if m.files[0].sha256 == bytes_sha256(b"new") {
            m.files.push(m.files[0].clone());
        }
        assert!(agent::apply(&file, &live, &m).is_err());
        assert_eq!(fs::read(&live).unwrap(), b"old");
    }
    for name in &MEMBERS[1..] {
        let sidecar = src.join(name);
        write(&sidecar, b"not part of snapshot");
        assert!(agent::apply(&file, &live, &manifest(b"new")).is_err());
        assert_eq!(fs::read(&live).unwrap(), b"old");
        fs::remove_file(sidecar).unwrap();
    }
    agent::apply(&file, &live, &manifest(b"new")).unwrap();
    assert_eq!(fs::read(&live).unwrap(), b"new");
    assert_eq!(fs::read_dir(&profile).unwrap().count(), 2);
}

#[test]
fn r217_rotation_resumes_after_partial_move_and_publish_without_mixing_sidecars() {
    for interrupt in 0..=4 {
        let (_tmp, profile) = root();
        let (journal, rolling, safety) = backup_set(&profile);
        let previous = safety.join("previous-agent");
        Directory::create(&previous).unwrap();
        for name in MEMBERS.iter().take(interrupt.min(3)) {
            fs::rename(rolling.join(name), previous.join(name)).unwrap();
        }
        if interrupt == 4 {
            write(&rolling.join(MEMBERS[3]), b"live journal");
        }
        let encoded = serde_json::to_vec(&journal).unwrap();
        let restored: RestoreJournal = serde_json::from_slice(&encoded).unwrap();
        for _ in 0..2 {
            agent_copies::finish(&profile, &restored).unwrap();
            assert_eq!(
                fs::read(previous.join(DATABASE)).unwrap(),
                b"previous backup"
            );
            assert_eq!(
                fs::read(previous.join(MEMBERS[1])).unwrap(),
                b"previous WAL"
            );
            assert_eq!(
                fs::read(previous.join(MEMBERS[2])).unwrap(),
                b"previous SHM"
            );
            assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
            assert_eq!(fs::read(rolling.join(MEMBERS[3])).unwrap(), b"live journal");
            assert!(!rolling.join(MEMBERS[1]).exists() && !rolling.join(MEMBERS[2]).exists());
            assert_eq!(fs::read(safety.join("0")).unwrap(), b"live backup");
        }
    }
}

#[test]
fn r217_changed_safety_copy_or_old_wal_refuses_rotation_before_retiring_primary() {
    for item in 0..4 {
        let (_tmp, profile) = root();
        let (mut journal, rolling, safety) = backup_set(&profile);
        match item {
            0 => fs::write(safety.join("3"), "changed").unwrap(),
            1 => fs::write(rolling.join(MEMBERS[1]), "changed").unwrap(),
            2 => journal.entries[3].saved = rolling.join(DATABASE),
            _ => journal.committed = false,
        }
        assert!(agent_copies::finish(&profile, &journal).is_err());
        assert_eq!(
            fs::read(rolling.join(DATABASE)).unwrap(),
            b"previous backup"
        );
        assert_eq!(fs::read(safety.join("0")).unwrap(), b"live backup");
    }
}

#[test]
fn r217_rollback_preflights_every_member_and_recovers_a_partial_live_family() {
    let (_tmp, profile) = root();
    let (mut journal, rolling, safety) = backup_set(&profile);
    journal.committed = false;
    let db = profile.join(DATABASE);
    let wal = profile.join(MEMBERS[1]);
    write(&db, b"partial database");
    write(&wal, b"new WAL");
    fs::write(safety.join("3"), b"changed").unwrap();
    assert!(rollback(&profile, &journal).is_err());
    assert_eq!(fs::read(&db).unwrap(), b"partial database");
    assert_eq!(fs::read(&wal).unwrap(), b"new WAL");
    fs::write(safety.join("3"), b"live journal").unwrap();
    let row = journal.entries.remove(1);
    assert!(rollback(&profile, &journal).is_err());
    journal.entries.insert(1, row);
    assert_eq!(fs::read(&db).unwrap(), b"partial database");
    fs::remove_file(&db).unwrap();
    for _ in 0..2 {
        rollback(&profile, &journal).unwrap();
        assert_eq!(fs::read(&db).unwrap(), b"live backup");
        assert_eq!(fs::read(profile.join(MEMBERS[3])).unwrap(), b"live journal");
        assert!(!wal.exists());
        assert_eq!(
            fs::read(rolling.join(DATABASE)).unwrap(),
            b"previous backup"
        );
    }
}

#[cfg(unix)]
#[test]
fn r217_staging_is_private_from_creation_and_existing_shared_folders_are_unchanged() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, parent) = root();
    let path = parent.join("new").join("profile");
    agent::prepare_profile(&path).unwrap();
    let stage = crate::orchestration::store::snapshot::temporary(&path, ".stage-").unwrap();
    let other = taomni_profile_locks::ProfileRoot::prepare(parent.join("other")).unwrap();
    let backups = other.path().join("backups");
    crate::backup::policy::create_local_directory(&backups, true).unwrap();
    for p in [
        path.as_path(),
        stage.path(),
        other.path(),
        backups.as_path(),
    ] {
        assert_eq!(fs::metadata(p).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let shared = path.join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o775)).unwrap();
    assert!(agent::prepare_profile(&shared).is_err());
    assert!(agent::private_child(&shared).is_err());
    assert_eq!(
        fs::metadata(shared).unwrap().permissions().mode() & 0o777,
        0o775
    );
}

#[test]
fn r217_snapshot_keeps_only_a_complete_standalone_sqlite_database() {
    let (_tmp, profile) = root();
    let stage = profile.join("snapshot");
    Directory::create(&stage).unwrap();
    let file = stage.join(DATABASE);
    let store = OrchestrationStore::open_in_memory("snapshot").unwrap();
    store.backup_to_path(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    let m = manifest(&bytes);
    let live = profile.join(DATABASE);
    agent::apply(&file, &live, &m).unwrap();
    let guard = Directory::open(&profile).unwrap();
    assert!(guard.family(true).unwrap());
    let store = OrchestrationStore::open_read_only(&live, "new").unwrap();
    let integrity: String = store
        .conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    drop(store);
    assert!(store_for_new_generation(&live).is_ok());
    assert!(!stage.join(MEMBERS[1]).exists());
}

fn store_for_new_generation(file: &Path) -> Result<OrchestrationStore, String> {
    OrchestrationStore::open(file, "next")
}

#[cfg(unix)]
#[test]
fn r217_restore_rejects_linked_inputs_and_orphaned_live_sidecars_without_touching_foreign_bytes() {
    use std::os::unix::fs::symlink;
    let (_tmp, profile) = root();
    let src = profile.join("source");
    let dst = profile.join(DATABASE);
    let linked = profile.join("other");
    write(&src, b"original");
    fs::hard_link(&src, &linked).unwrap();
    assert!(agent::publish(&src, &dst, None, None, false).is_err());
    fs::remove_file(linked).unwrap();
    symlink(&src, &dst).unwrap();
    assert!(agent::publish(&src, &dst, None, None, true).is_err());
    assert_eq!(fs::read(&src).unwrap(), b"original");
    fs::remove_file(&dst).unwrap();
    write(&profile.join(MEMBERS[1]), b"unclaimed WAL");
    let temp = profile.join("staged");
    Directory::create(&temp).unwrap();
    assert!(agent::prepare_staging(&profile, &temp, &manifest(b"new")).is_err());
    assert_eq!(
        fs::read(profile.join(MEMBERS[1])).unwrap(),
        b"unclaimed WAL"
    );
    assert!(!dst.exists());
}

#[cfg(windows)]
#[test]
#[ignore = "real Windows DACL, open handles and replacement on an isolated QA runner"]
fn native_agent_restore_preserves_directory_acl_and_unmixed_safety_copy() {
    use taomni_profile_locks::windows_private_files::PrivateSqlite;
    let (_temp, profile) = root();
    let (journal, rolling, safety) = backup_set(&profile);
    let live = profile.join(DATABASE);
    let store = OrchestrationStore::open(&live, "g").unwrap();
    let incoming = profile.join("restore");
    Directory::create(&incoming).unwrap();
    let src = incoming.join(DATABASE);
    store.backup_to_path(&src).unwrap();
    let m = manifest(&fs::read(&src).unwrap());
    assert!(agent::apply(&src, &live, &m).is_err());
    drop(store);
    let folder = Directory::open(&profile).unwrap();
    agent::apply(&src, &live, &m).unwrap();
    assert!(folder.family(true).unwrap());
    let db = PrivateSqlite::open(&live, false).unwrap();
    db.verify().unwrap();
    agent_copies::finish(&profile, &journal).unwrap();
    assert!(!rolling.join(MEMBERS[1]).exists());
    assert_eq!(
        fs::read(safety.join("previous-agent").join(MEMBERS[1])).unwrap(),
        b"previous WAL"
    );
    drop(db);
    let link = profile.join("other.db");
    fs::hard_link(&live, &link).unwrap();
    assert!(folder.family(true).is_err());
}

#[test]
#[ignore = "hosted restore staging and restart path with a disposable private profile"]
fn native_agent_sqlite_replacement_and_reopen() {
    use crate::backup::{
        archive_writer::{StagedFile, pack_staged_archive},
        restore::stage_restore_to_dir,
    };
    use crate::runtime::generation;
    use taomni_profile_locks::{ProfileRestoreLease, ProfileRoot};
    let (temp, profile) = root();
    let root = ProfileRoot::prepare(&profile).unwrap();
    let _exclusive = ProfileRestoreLease::try_acquire(&root).unwrap();
    let generation = generation::current(&profile).unwrap();
    let mut source = OrchestrationStore::open_in_memory("archive").unwrap();
    source.save_max_concurrent_slots(7).unwrap();
    let named = temp.path().join("backup.db");
    source.backup_to_path(&named).unwrap();
    let archive = temp.path().join("backup.taobak");
    pack_staged_archive(
        &[StagedFile {
            archive_path: agent::ARCHIVE.into(),
            disk_path: named,
        }],
        "test",
        "core",
        None,
        &archive,
    )
    .unwrap();
    let path = profile.join(DATABASE);
    let mut current = OrchestrationStore::open(&path, "live").unwrap();
    current.save_max_concurrent_slots(4).unwrap();
    drop(current);
    stage_restore_to_dir(&profile, &archive, None).unwrap();
    let staged = profile.join(PENDING_RESTORE_DIR).join("databases");
    let unapproved = staged.join(MEMBERS[1]);
    write(&unapproved, b"unapproved staged WAL");
    assert!(apply_pending_restore(&profile).is_err());
    assert_eq!(generation::current(&profile).unwrap(), generation);
    assert_eq!(
        OrchestrationStore::open_read_only(&path, "live")
            .unwrap()
            .max_concurrent_slots(),
        4
    );
    fs::remove_file(unapproved).unwrap();
    apply_pending_restore(&profile).unwrap();
    let next = generation::current(&profile).unwrap();
    assert_ne!(generation, next);
    apply_pending_restore(&profile).unwrap();
    assert_eq!(generation::current(&profile).unwrap(), next);
    assert_eq!(
        OrchestrationStore::open(&path, "new")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
    let prior = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    assert_eq!(
        OrchestrationStore::open_read_only(&prior, "old")
            .unwrap()
            .max_concurrent_slots(),
        4
    );
    assert!(!profile.join(JOURNAL_FILE).exists());
    assert!(!profile.join(PENDING_RESTORE_DIR).exists());
}
