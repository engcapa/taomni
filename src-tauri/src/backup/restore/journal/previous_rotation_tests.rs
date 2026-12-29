//! Exercise the real archive staging and restart journal path. History is
//! supplementary evidence only and must not change normal replacement.
use super::*;
use crate::backup::{
    archive_writer::{StagedFile, pack_staged_archive},
    restore::stage_restore_to_dir,
};
use crate::runtime::generation;
use taomni_profile_locks::{
    ProfileRestoreLease, ProfileRoot,
    windows_private_files::{
        inspect_previous_agents, inspect_restore_parents, write_private_atomic,
    },
};

#[test]
#[ignore = "Hosted Windows with private local NTFS, actual SQLite and repeated restart-time rotations"]
fn native_previous_agent_lists_only_retired_generations_after_restart_rotation() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let _exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    // This direct staging fixture does not acquire the desktop operation
    // guard. Create its normal persistent marker in the disposable profile.
    let marker = profile.join(".backup-operation.lock");
    if !marker.exists() {
        write_private_atomic(&marker, b"", false).unwrap();
    }
    let mut epoch = generation::current(&profile).unwrap();
    let live = profile.join(DATABASE);
    let mut current = OrchestrationStore::open(&live, "initial").unwrap();
    current.save_max_concurrent_slots(3).unwrap();
    drop(current);
    let legacy = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    let mut prior = Vec::new();
    for n in 4..=6 {
        if n > 4 {
            prior.push(file_sha256(&legacy).unwrap());
        }
        let mut source = OrchestrationStore::open_in_memory("source").unwrap();
        source.save_max_concurrent_slots(n).unwrap();
        let file = temp.path().join(format!("db-{n}"));
        source.backup_to_path(&file).unwrap();
        let archive = temp.path().join(format!("example-{n}.taobak"));
        pack_staged_archive(
            &[StagedFile {
                archive_path: agent::ARCHIVE.into(),
                disk_path: file,
            }],
            "test",
            "core",
            None,
            &archive,
        )
        .unwrap();
        stage_restore_to_dir(&profile, &archive, None).unwrap();
        apply_pending_restore(&profile).unwrap();
        let new_generation = generation::current(&profile).unwrap();
        assert_ne!(epoch, new_generation);
        epoch = new_generation;
        let copies = inspect_previous_agents(&profile, || true).unwrap();
        assert_eq!((copies.blocked, copies.empty), (0, 1));
        assert_eq!(copies.copies.len(), prior.len());
        let parents = inspect_restore_parents(&profile, || true).unwrap();
        assert!(!parents.backups_read_shared);
        assert_eq!(
            (parents.blocked, parents.empty, parents.needs_previous),
            (0, 1, 0)
        );
        assert_eq!(parents.parents.len(), prior.len());
        for (parent, copy) in parents.parents.iter().zip(&copies.copies) {
            assert_eq!(parent.id, copy.id);
            assert_eq!(parent.files, copy.files);
            assert_eq!(parent.database_bytes, copy.database_bytes);
            assert!(!parent.change_directory);
            assert!(parent.numbered_files > 0 && parent.numbered_bytes > 0);
        }
        let mut found = Vec::new();
        for copy in &copies.copies {
            assert!(!copy.changes() && !copy.outer_read_shared);
            assert!(copy.files.contains(&DATABASE));
            let member = profile
                .join("backups")
                .join(format!("restore-{}", copy.id))
                .join("previous-agent")
                .join(DATABASE);
            found.push(file_sha256(&member).unwrap());
        }
        found.sort();
        prior.sort();
        assert_eq!(found, prior);
        apply_pending_restore(&profile).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), epoch);
        assert_eq!(inspect_previous_agents(&profile, || true).unwrap(), copies);
        assert_eq!(inspect_restore_parents(&profile, || true).unwrap(), parents);
        assert_eq!(
            OrchestrationStore::open_read_only(&live, "current")
                .unwrap()
                .max_concurrent_slots(),
            n
        );
        assert!(!profile.join(JOURNAL_FILE).exists());
        assert!(!profile.join(RESTORE_INTENT_FILE).exists());
        assert!(!profile.join(PENDING_RESTORE_DIR).exists());
    }
}
