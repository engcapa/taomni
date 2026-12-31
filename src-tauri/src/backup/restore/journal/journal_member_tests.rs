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
        inspect_restore_parents, review_committed_agent_member, review_published_agent_member,
        review_restore_parent_acl, review_rotating_agent_member, write_private_atomic,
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

#[test]
#[ignore = "Hosted Windows NTFS after Agent publication and before the original intent is cleared"]
fn native_agent_finished_publication_rechecks_all_original_evidence_across_both_restart_boundaries()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    run_until(true, true, Some(false));
    run_until(false, true, Some(false));
    run_until(false, false, Some(true));
}

fn run(mismatched_generation: bool, partial: bool) {
    run_until(mismatched_generation, partial, None)
}

fn staged_fixture(
    temp: &tempfile::TempDir,
    profile: &Path,
    has_prior: bool,
) -> (PathBuf, PathBuf, Option<String>) {
    staged_fixture_in_order(temp, profile, has_prior, false)
}

fn staged_fixture_in_order(
    temp: &tempfile::TempDir,
    profile: &Path,
    has_prior: bool,
    agent_first: bool,
) -> (PathBuf, PathBuf, Option<String>) {
    staged_databases(temp, profile, has_prior, agent_first, false)
}

fn staged_databases(
    temp: &tempfile::TempDir,
    profile: &Path,
    has_prior: bool,
    agent_first: bool,
    include_notes: bool,
) -> (PathBuf, PathBuf, Option<String>) {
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
    let mut staged = vec![
        StagedFile {
            archive_path: "databases/taomni.db".into(),
            disk_path: sessions,
        },
        StagedFile {
            archive_path: agent::ARCHIVE.into(),
            disk_path: file,
        },
    ];
    if agent_first {
        staged.swap(0, 1);
    }
    if include_notes {
        let notes = temp.path().join("notes-source.db");
        database(&notes, 6);
        staged.push(StagedFile {
            archive_path: "databases/notes.db".into(),
            disk_path: notes,
        });
    }
    pack_staged_archive(&staged, "unit", "custom", None, &archive).unwrap();
    let prior = has_prior.then(|| {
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
    stage_restore_to_dir(profile, &archive, None).unwrap();
    (path, desktop, prior)
}

// An explicit publication stop tests the real producer first before,
// then after, its additional desktop compatibility copies.
fn run_until(mismatched_generation: bool, has_prior: bool, after_compatibility: Option<bool>) {
    let published = after_compatibility.is_some();
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let epoch = generation::current(&profile).unwrap();
    let (path, desktop, prior) = staged_fixture(&temp, &profile, has_prior);

    if let Some(after) = after_compatibility {
        if after {
            agent_copies::INTERRUPT_AFTER_COMPATIBILITY.with(|stop| stop.set(true));
        } else {
            agent_copies::INTERRUPT_AFTER_PUBLISH.with(|stop| stop.set(true));
        }
    } else if has_prior {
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
    if published {
        assert_eq!(
            file_sha256(&rolling).unwrap(),
            file_sha256(&member.saved).unwrap()
        );
    } else {
        assert!(!rolling.exists());
    }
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
    } else if published {
        assert!(
            fs::read_dir(dir.join("previous-agent"))
                .unwrap()
                .next()
                .is_none()
        );
    } else {
        assert!(!dir.join("previous-agent").exists());
    }
    assert_eq!(fs::read(&control).unwrap(), saved_control);
    assert_eq!(generation::current(&profile).unwrap(), expected_epoch);
    if published {
        assert!(error.contains("--agent-published-members"));
        assert_eq!(
            file_sha256(&rolling).unwrap(),
            file_sha256(&member.saved).unwrap()
        );
    } else {
        assert!(!rolling.exists());
    }
    assert!(review_published_agent_member(&profile, None, |_, _, _, _| panic!("active")).is_err());
    assert!(review_committed_agent_member(&profile, None, |_, _| panic!("active")).is_err());
    assert!(review_rotating_agent_member(&profile, None, |_, _, _| panic!("active")).is_err());
    drop(mode);
    assert!(inspect_restore_parents(&profile, || true).is_err());
    assert!(review_restore_parent_acl(&profile, id, true, |_, _, _| panic!("journal")).is_err());

    if mismatched_generation {
        assert!(
            review_published_agent_member(&profile, None, |_, _, _, _| panic!(
                "changed generation"
            ))
            .is_err()
        );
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
    if let Some(after) = after_compatibility {
        assert!(
            review_committed_agent_member(&profile, None, |_, _| panic!("earlier stage")).is_err()
        );
        assert!(
            review_rotating_agent_member(&profile, None, |_, _, _| panic!("partial stage"))
                .is_err()
        );
        let extra = rolling.parent().unwrap().join("taomni.db");
        let extra_digest = after.then(|| file_sha256(&extra).unwrap());
        if let Some(digest) = &extra_digest {
            assert_eq!(digest, &original[1])
        } else {
            assert!(!extra.exists())
        }
        let counts = (usize::from(has_prior), 1usize);
        let mut evidence = Vec::new();
        assert!(
            review_published_agent_member(&profile, None, |view, position, matched, proof| {
                assert_eq!(view.id, id);
                assert_eq!(view.guarded_files, 1);
                assert_eq!(view.remaining(), 1);
                assert_eq!(view.members[0].ordinal, 0);
                assert_eq!(position.moved.len(), counts.0);
                assert_eq!(position.published, [DATABASE]);
                assert!(position.remaining_old.is_empty());
                assert!(position.pending_publish.is_empty());
                assert_eq!(matched, usize::from(after));
                evidence = proof.to_vec();
                false
            })
            .unwrap()
            .is_none()
        );
        let chosen = Some((id, 0, counts.0, counts.1));
        let (current, progress, checked) =
            review_published_agent_member(&profile, chosen, |_, _, _, proof| proof == evidence)
                .unwrap()
                .unwrap();
        assert_eq!(current.remaining(), 0);
        assert_eq!(progress.published, [DATABASE]);
        assert_eq!(checked, usize::from(after));
        assert!(
            review_published_agent_member(&profile, chosen, |_, _, _, _| true)
                .unwrap()
                .is_none()
        );
        assert_eq!(file_sha256(&rolling).unwrap(), original[0]);
        if let Some(digest) = extra_digest {
            assert_eq!(file_sha256(&extra).unwrap(), digest)
        } else {
            assert!(!extra.exists())
        }
        assert_eq!(snapshot(), original);
        assert_eq!(generation::current(&profile).unwrap(), next);
    } else if let Some(digest) = &prior {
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
    assert!(
        review_published_agent_member(&profile, None, |_, _, _, _| panic!("no journal")).is_err()
    );
    assert!(review_rotating_agent_member(&profile, None, |_, _, _| panic!("no journal")).is_err());
    assert!(review_committed_agent_member(&profile, None, |_, _| panic!("no journal")).is_err());
}

#[path = "restart_member_tests.rs"]
mod restart;

#[path = "first_input_tests.rs"]
mod first_input;
#[path = "uncommitted_member_tests.rs"]
mod uncommitted;

#[path = "replaced_member_tests.rs"]
mod replaced;

#[path = "closed_member_tests.rs"]
mod closed;

#[path = "pending_member_tests.rs"]
mod pending;
