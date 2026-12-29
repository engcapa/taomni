//! Stop after the actual committed journal write. Use the exact production
//! control bytes, sorted slots, archive, replacement and restart recovery.
use super::*;
use crate::backup::{
    archive_writer::{StagedFile, pack_staged_archive},
    coordination::ProfileLease,
    restore::stage_restore_to_dir,
};
use crate::runtime::generation;
use taomni_profile_locks::{
    LegacyDesktopLease, ProfileRestoreLease, ProfileRoot,
    windows_private_files::{
        inspect_restore_parents, review_committed_agent_member, review_restore_parent_acl,
        review_rotating_agent_member, write_private_atomic,
    },
};

fn database(path: &Path, version: u32) {
    rusqlite::Connection::open(path)
        .unwrap()
        .pragma_update(None, "user_version", version)
        .unwrap();
}

fn share(path: &Path) {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let output = std::process::Command::new(exe)
        .arg(path)
        .args(["/grant", "*S-1-1-0:R"])
        .output()
        .unwrap();
    assert!(output.status.success());
}

#[test]
#[ignore = "Hosted Windows NTFS with a committed restore, real SQLite and a repeated desktop restart"]
fn native_agent_committed_ordinal_permissions_unblock_only_the_original_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    run(true, false);
    run(false, false);
}

#[test]
#[ignore = "Hosted Windows NTFS stops after an actual private rename and resumes ONLY via normal startup"]
fn native_agent_partial_rotation_preserves_the_original_generation_and_resumes_once_after_review() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    run(true, true);
    run(false, true);
}

fn run(mismatched_generation: bool, partial: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let epoch = generation::current(&profile).unwrap();
    let path = profile.join(DATABASE);
    let mut current = OrchestrationStore::open(&path, "live").unwrap();
    current.save_max_concurrent_slots(4).unwrap();
    drop(current);
    let desktop = profile.join("taomni.db");
    database(&desktop, 1);
    database(&profile.join("notes.db"), 2);
    database(&profile.join("vault.db"), 3);
    for name in [".backup-operation.lock", "orchestration.writer.lock"] {
        if !profile.join(name).exists() {
            write_private_atomic(&profile.join(name), b"", false).unwrap();
        }
    }

    let mut source = OrchestrationStore::open_in_memory("source").unwrap();
    source.save_max_concurrent_slots(7).unwrap();
    let file = temp.path().join("source.db");
    source.backup_to_path(&file).unwrap();
    let sessions = temp.path().join("sessions.db");
    database(&sessions, 4);
    let archive = temp.path().join("sessions.taobak");
    pack_staged_archive(
        &[
            StagedFile {
                archive_path: "databases/taomni.db".into(),
                disk_path: sessions,
            },
            StagedFile {
                archive_path: agent::ARCHIVE.into(),
                disk_path: file,
            },
        ],
        "unit",
        "custom",
        None,
        &archive,
    )
    .unwrap();
    let prior = partial.then(|| {
        let backups = profile.join("backups");
        let _parent = agent::private_child(&backups).unwrap();
        let safety = backups.join("pre_restore_safety_copy");
        let _folder = agent::private_child(&safety).unwrap();
        let mut old = OrchestrationStore::open_in_memory("earlier").unwrap();
        old.save_max_concurrent_slots(2).unwrap();
        let first = safety.join(DATABASE);
        old.backup_to_path(&first).unwrap();
        file_sha256(&first).unwrap()
    });
    stage_restore_to_dir(&profile, &archive, None).unwrap();

    if partial {
        agent_copies::INTERRUPT_AFTER_MOVE.with(|stop| stop.set(true));
    } else {
        agent_copies::INTERRUPT_ONCE.with(|stop| stop.set(true));
    }
    assert!(apply_pending_restore(&profile).is_err());
    let next = generation::current(&profile).unwrap();
    assert_ne!(epoch, next);
    let control = profile.join(JOURNAL_FILE);
    let intent = profile.join(RESTORE_INTENT_FILE);
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    assert!(journal.committed && journal.agent_copies.is_some());
    assert_eq!(journal.profile_generation.as_ref(), Some(&next));
    assert_eq!(journal.entries.len(), 8);
    let member = &journal.entries[0];
    assert_eq!(member.path, path);
    assert_eq!(journal.entries[4].path, desktop);
    let dir = member.saved.parent().unwrap();
    let id = dir
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let staged = profile.join(PENDING_RESTORE_DIR).join(agent::ARCHIVE);
    let rolling = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    assert!(!rolling.exists());
    share(&member.saved);
    let saved_control = fs::read(&control).unwrap();
    let expected_epoch = if mismatched_generation {
        let unrelated = generation::begin_restore(&profile).unwrap();
        assert_ne!(unrelated, next);
        unrelated
    } else {
        next.clone()
    };
    drop(exclusive);
    let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(error.contains("--agent-journal-members"));
    assert!(!error.contains(id));
    let retired = dir.join("previous-agent").join(DATABASE);
    if let Some(digest) = &prior {
        assert!(error.contains("--agent-rotating-members"));
        assert_eq!(file_sha256(&retired).unwrap(), *digest);
    } else {
        assert!(!dir.join("previous-agent").exists());
    }
    assert_eq!(fs::read(&control).unwrap(), saved_control);
    assert_eq!(generation::current(&profile).unwrap(), expected_epoch);
    assert!(!rolling.exists());
    assert!(review_committed_agent_member(&profile, None, |_, _| panic!("active")).is_err());
    assert!(review_rotating_agent_member(&profile, None, |_, _, _| panic!("active")).is_err());
    drop(mode);
    assert!(inspect_restore_parents(&profile, || true).is_err());
    assert!(review_restore_parent_acl(&profile, id, true, |_, _, _| panic!("journal")).is_err());

    if mismatched_generation {
        assert!(
            review_committed_agent_member(&profile, None, |_, _| panic!("changed generation"))
                .is_err()
        );
        assert!(
            review_rotating_agent_member(&profile, None, |_, _, _| panic!("changed generation"))
                .is_err()
        );
        assert_eq!(fs::read(&control).unwrap(), saved_control);
        assert_eq!(generation::current(&profile).unwrap(), expected_epoch);
        return;
    }

    let snapshot = || {
        [
            &member.saved,
            &journal.entries[4].saved,
            &desktop,
            &path,
            &control,
            &intent,
            &staged,
        ]
        .map(|file| file_sha256(file).unwrap())
    };
    let original = snapshot();
    if let Some(digest) = &prior {
        assert!(
            review_committed_agent_member(&profile, None, |_, _| panic!("wrong scope")).is_err()
        );
        let mut evidence = Vec::new();
        assert!(
            review_rotating_agent_member(&profile, None, |view, progress, proof| {
                assert_eq!(view.id, id);
                assert_eq!(view.guarded_files, 1);
                assert_eq!(view.remaining(), 1);
                assert_eq!(view.members[0].ordinal, 0);
                assert_eq!(progress.completed_steps(), 1);
                assert_eq!(progress.moved, [DATABASE]);
                assert!(progress.remaining_old.is_empty());
                assert!(progress.published.is_empty());
                assert_eq!(progress.pending_publish.last().copied(), Some(DATABASE));
                evidence = proof.to_vec();
                false
            })
            .unwrap()
            .is_none()
        );
        let chosen = Some((id, 0, 1));
        let (review, position) =
            review_rotating_agent_member(&profile, chosen, |_, _, proof| proof == evidence)
                .unwrap()
                .unwrap();
        assert_eq!(review.remaining(), 0);
        assert_eq!(position.completed_steps(), 1);
        assert!(
            review_rotating_agent_member(&profile, chosen, |_, _, _| true)
                .unwrap()
                .is_none()
        );
        assert_eq!(snapshot(), original);
        assert_eq!(file_sha256(&retired).unwrap(), *digest);
        assert!(!rolling.exists());
    } else {
        assert!(
            review_rotating_agent_member(&profile, None, |_, _, _| panic!("no movement")).is_err()
        );
        let mut ticket = Vec::new();
        assert!(
            review_committed_agent_member(&profile, None, |view, proof| {
                assert_eq!(view.id, id);
                assert_eq!(view.remaining(), 1);
                assert_eq!(view.members[0].name, DATABASE);
                assert!(view.members[0].change);
                assert_eq!(view.guarded_files, 1);
                ticket = proof.to_vec();
                false
            })
            .unwrap()
            .is_none()
        );
        let fresh =
            review_committed_agent_member(&profile, Some((id, 0)), |_, proof| proof == ticket)
                .unwrap()
                .unwrap();
        assert_eq!(fresh.remaining(), 0);
        assert_eq!(snapshot(), original);
        assert!(!rolling.exists());
        assert!(
            review_committed_agent_member(&profile, Some((id, 0)), |_, _| true)
                .unwrap()
                .is_none()
        );
    }
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let restarted = ProfileLease::prepare(&profile, || {}).unwrap();
    drop(restarted);
    let second = ProfileLease::prepare(&profile, || {}).unwrap();
    assert_eq!(generation::current(&profile).unwrap(), next);
    for legacy in [control, intent, profile.join(PENDING_RESTORE_DIR)] {
        assert!(!legacy.exists());
    }
    assert_eq!(file_sha256(&member.saved).unwrap(), original[0]);
    assert_eq!(file_sha256(&journal.entries[4].saved).unwrap(), original[1]);
    assert_eq!(file_sha256(&desktop).unwrap(), original[2]);
    assert_eq!(
        OrchestrationStore::open_read_only(&rolling, "old")
            .unwrap()
            .max_concurrent_slots(),
        4
    );
    assert_eq!(
        OrchestrationStore::open(&path, "new")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
    if let Some(digest) = &prior {
        assert_eq!(file_sha256(&retired).unwrap(), *digest);
        assert_eq!(
            OrchestrationStore::open_read_only(&retired, "retired")
                .unwrap()
                .max_concurrent_slots(),
            2
        );
    }
    drop(second);
    drop(_mode);
    assert!(review_rotating_agent_member(&profile, None, |_, _, _| panic!("no journal")).is_err());
    assert!(review_committed_agent_member(&profile, None, |_, _| panic!("no journal")).is_err());
}
