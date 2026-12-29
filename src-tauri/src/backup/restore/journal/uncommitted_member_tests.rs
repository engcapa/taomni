//! Interrupt the actual restore before and after its first replacement.
//! Offline DACL approval requires every original preimage. Normal rollback
//! still handles interruption after a replacement when no permission is lost.
use super::*;
use taomni_profile_locks::windows_private_files::review_uncommitted_agent_member;

#[test]
#[ignore = "Hosted Windows NTFS with a fresh journal, two SQLite families, offline DACL and two normal restarts"]
fn native_agent_uncommitted_rollback_only_accepts_unchanged_active_files_before_a_normal_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    exercise(false, true, false);
    exercise(true, false, false);
    exercise(true, true, false);
    exercise(false, true, true);
}

fn exercise(after_one: bool, share_ordinal: bool, mismatched_generation: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let epoch = generation::current(&profile).unwrap();
    let (path, desktop, prior) = staged_fixture(&temp, &profile, true);
    let sentinel = if after_one {
        agent_copies::INTERRUPT_FIRST_FILE.with(|stop| stop.set(true));
        "Hosted interruption after the first file replacement"
    } else {
        agent_copies::INTERRUPT_UNCOMMITTED.with(|stop| stop.set(true));
        "Hosted interruption before file replacement"
    };
    assert_eq!(apply_pending_restore(&profile).unwrap_err(), sentinel);
    let next = generation::current(&profile).unwrap();
    assert_ne!(epoch, next);
    let control = profile.join(JOURNAL_FILE);
    let intent = profile.join(RESTORE_INTENT_FILE);
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    assert!(!journal.committed && journal.agent_copies.is_some());
    assert_eq!(journal.profile_generation.as_ref(), Some(&next));
    assert_eq!(journal.entries.len(), 8);
    let member = &journal.entries[0];
    assert_eq!(member.path, path);
    assert_eq!(journal.entries[4].path, desktop);
    let directory = member.saved.parent().unwrap();
    let id = directory
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let rolling = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    let retired = directory.join("previous-agent");
    let markers = [
        member.saved.clone(),
        journal.entries[4].saved.clone(),
        path.clone(),
        desktop.clone(),
        control.clone(),
        intent.clone(),
        profile.join(PENDING_RESTORE_DIR).join(agent::ARCHIVE),
        profile
            .join(PENDING_RESTORE_DIR)
            .join("databases/taomni.db"),
        rolling.clone(),
    ];
    let snapshot = || markers.each_ref().map(|p| file_sha256(p).unwrap());
    let original = snapshot();
    assert_eq!(original[8], prior.unwrap());
    assert_eq!(
        usize::from(original[0] != original[2]) + usize::from(original[1] != original[3]),
        usize::from(after_one)
    );
    assert!(!retired.exists());
    drop(exclusive);
    if share_ordinal {
        share(&member.saved);
        let expected_epoch = if mismatched_generation {
            let unrelated = generation::begin_restore(&profile).unwrap();
            assert_ne!(unrelated, next);
            unrelated
        } else {
            next.clone()
        };
        let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
        assert!(error.contains("--agent-uncommitted-members"));
        for other in [
            id,
            "--agent-journal-members",
            "--agent-rotating-members",
            "--agent-published-members",
        ] {
            assert!(!error.contains(other));
        }
        assert_eq!(snapshot(), original);
        assert_eq!(generation::current(&profile).unwrap(), expected_epoch);
        assert!(
            review_uncommitted_agent_member(&profile, None, |_, _, _, _| panic!("active desktop"))
                .is_err()
        );
        drop(mode);
        assert!(inspect_restore_parents(&profile, || true).is_err());
        assert!(
            review_committed_agent_member(&profile, None, |_, _| panic!("wrong journal")).is_err()
        );
        assert!(
            review_rotating_agent_member(&profile, None, |_, _, _| panic!("wrong journal"))
                .is_err()
        );
        assert!(
            review_published_agent_member(&profile, None, |_, _, _, _| panic!("wrong journal"))
                .is_err()
        );
        if mismatched_generation || after_one {
            assert!(
                review_uncommitted_agent_member(&profile, None, |_, _, _, _| panic!(
                    "changed original"
                ))
                .is_err()
            );
            assert_eq!(snapshot(), original);
            assert!(!retired.exists());
            assert_eq!(generation::current(&profile).unwrap(), expected_epoch);
            return;
        }
        let mut evidence = Vec::new();
        assert!(
            review_uncommitted_agent_member(&profile, None, |view, files, absent, proof| {
                assert_eq!(view.id, id);
                assert_eq!((files, absent), (2, 6));
                assert_eq!(view.guarded_files, 1);
                assert_eq!(view.remaining(), 1);
                assert_eq!(view.members[0].ordinal, 0);
                assert_eq!(view.members[0].name, DATABASE);
                evidence = proof.to_vec();
                false
            })
            .unwrap()
            .is_none()
        );
        let selected = Some((id, 0, 2, 6));
        let (view, files, absent) =
            review_uncommitted_agent_member(&profile, selected, |_, _, _, proof| {
                proof == evidence.as_slice()
            })
            .unwrap()
            .unwrap();
        assert_eq!((files, absent), (2, 6));
        assert_eq!(view.remaining(), 0);
        assert!(
            review_uncommitted_agent_member(&profile, selected, |_, _, _, _| true)
                .unwrap()
                .is_none()
        );
        assert_eq!(snapshot(), original);
        assert!(!retired.exists());
        assert_eq!(generation::current(&profile).unwrap(), next);
    } else {
        drop(mode);
    }
    // Only this ordinary desktop restart, never the review, can roll back.
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _desktop = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), next);
        for gone in [
            &control,
            &intent,
            &profile.join(PENDING_RESTORE_DIR),
            &retired,
        ] {
            assert!(!gone.exists());
        }
        for (file, ordinal) in [
            (&path, 0),
            (&desktop, 1),
            (&member.saved, 0),
            (&journal.entries[4].saved, 1),
            (&rolling, 8),
        ] {
            assert_eq!(file_sha256(file).unwrap(), original[ordinal]);
        }
    }
    assert_eq!(
        OrchestrationStore::open_read_only(&path, "restored")
            .unwrap()
            .max_concurrent_slots(),
        4
    );
    assert_eq!(
        OrchestrationStore::open_read_only(&rolling, "older")
            .unwrap()
            .max_concurrent_slots(),
        2
    );
    drop(mode);
    assert!(
        review_uncommitted_agent_member(&profile, None, |_, _, _, _| panic!(
            "journal already removed"
        ))
        .is_err()
    );
}
