//! Exercise the actual restore and restart under a disposable QA profile.
//! All ACL mutations below are confined to temporary test data on NTFS.
use super::*;
use taomni_profile_locks::windows_private_files::pending_agent_restore::{
    InputPhase, InputSource, review_first_inputs, review_uncommitted_inputs,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Condition {
    First,
    ChangedEpoch,
    Lost,
    Changed,
    Unexpected,
    MissingDirectory,
    SharedPrior,
    SharedStage,
}

#[test]
#[ignore = "Hosted Windows NTFS: original manifest, untouched and replaced pre-commit phases and two restarts"]
fn native_agent_first_input_only_the_verified_staged_role_unblocks_a_normal_rollback() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for phase in [InputPhase::Unchanged, InputPhase::Replacing] {
        for agent_first in [false, true] {
            exercise(Condition::First, phase, agent_first);
        }
    }
}

#[test]
#[ignore = "Hosted Windows NTFS: an absent original, stale generation, lost or unexpected prior remain blocked"]
fn native_agent_first_input_never_rebinds_unverified_originals_or_cleans_a_shared_stage() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for condition in [
        Condition::ChangedEpoch,
        Condition::Lost,
        Condition::Changed,
        Condition::Unexpected,
        Condition::MissingDirectory,
        Condition::SharedPrior,
        Condition::SharedStage,
    ] {
        exercise(condition, InputPhase::Replacing, true);
    }
}

fn exercise(condition: Condition, phase: InputPhase, agent_first: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let has_old = matches!(
        condition,
        Condition::Lost | Condition::Changed | Condition::SharedPrior | Condition::SharedStage
    );
    let (active, desktop, prior) = staged_fixture_in_order(&temp, &profile, has_old, agent_first);
    let sentinel = if phase == InputPhase::Replacing {
        agent_copies::INTERRUPT_FIRST_FILE.with(|s| s.set(true));
        "Hosted interruption after the first file replacement"
    } else {
        agent_copies::INTERRUPT_UNCOMMITTED.with(|s| s.set(true));
        "Hosted interruption before file replacement"
    };
    assert_eq!(apply_pending_restore(&profile).unwrap_err(), sentinel);
    let control = profile.join(JOURNAL_FILE);
    let intent = profile.join(RESTORE_INTENT_FILE);
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    assert!(!journal.committed);
    let rolling = profile.join("backups/pre_restore_safety_copy");
    let old = rolling.join(DATABASE);
    let staged = profile.join(PENDING_RESTORE_DIR).join(agent::ARCHIVE);
    let saved = journal
        .entries
        .iter()
        .find(|r| r.path == active)
        .unwrap()
        .saved
        .clone();
    let other = journal
        .entries
        .iter()
        .find(|r| r.path == desktop)
        .unwrap()
        .saved
        .clone();
    let retired = saved.parent().unwrap().join("previous-agent");
    let slots = journal.agent_copies.as_ref().unwrap().previous_digests();
    assert_eq!(slots, [prior.as_deref(), None, None, None]);
    assert_eq!(old.exists(), has_old);
    let before = generation::current(&profile).unwrap();
    match condition {
        Condition::First | Condition::ChangedEpoch | Condition::SharedStage => share(&staged),
        Condition::Lost => fs::remove_file(&old).unwrap(),
        Condition::Changed => fs::write(&old, b"other complete prior").unwrap(),
        Condition::Unexpected => write(&old, b"unexpected private primary"),
        Condition::MissingDirectory => fs::remove_dir(&rolling).unwrap(),
        Condition::SharedPrior => share(&old),
    }
    let snapshot = || {
        [
            &control, &intent, &active, &desktop, &saved, &other, &staged,
        ]
        .map(|p| file_sha256(p).unwrap())
    };
    let original = snapshot();
    let prior_now = fs::read(&old).ok();
    let epoch = if condition == Condition::ChangedEpoch {
        let value = generation::begin_restore(&profile).unwrap();
        assert_ne!(before, value);
        value
    } else {
        before
    };
    // The same protection is required when a direct apply itself fails.
    assert!(
        rollback(&profile, &journal)
            .unwrap_err()
            .contains("--agent-first-inputs")
    );
    assert_eq!(snapshot(), original);
    drop(exclusive);
    let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(error.contains("--agent-first-inputs"));
    assert!(!error.contains(profile.to_str().unwrap()));
    assert_eq!(snapshot(), original);
    assert_eq!(fs::read(&old).ok(), prior_now);
    assert_eq!(generation::current(&profile).unwrap(), epoch);
    assert!(!retired.exists());
    assert!(review_first_inputs(&profile, phase, None, |_, _| panic!("desktop lease")).is_err());
    drop(mode);
    if condition != Condition::First {
        assert!(review_first_inputs(&profile, phase, None, |_, _| panic!("wrong scope")).is_err());
        assert_eq!(snapshot(), original);
        return;
    }
    assert!(review_uncommitted_inputs(&profile, phase, None, |_, _| panic!("no prior")).is_err());
    let mut chosen = None;
    let mut proof = Vec::new();
    let result = review_first_inputs(&profile, phase, None, |view, pinned| {
        assert!(view.rolling.is_empty());
        assert_eq!(view.staged_files, 2);
        assert_eq!(view.numbered.guarded_files, 1);
        assert_eq!(view.numbered.remaining(), 0);
        let rows = view
            .inputs
            .iter()
            .filter(|r| r.shared_read)
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, InputSource::Staged);
        assert_eq!(rows[0].name, DATABASE);
        chosen = Some(rows[0]);
        proof = pinned.to_vec();
        false
    })
    .unwrap();
    assert!(result.is_none() && chosen.is_some() && !proof.is_empty());
    let applied = review_first_inputs(&profile, phase, chosen.as_ref(), |_, pinned| {
        pinned == proof.as_slice()
    })
    .unwrap()
    .unwrap();
    assert!(!applied.inputs.iter().any(|row| row.shared_read));
    assert!(
        review_first_inputs(&profile, phase, chosen.as_ref(), |_, _| panic!("replay")).is_err()
    );
    assert_eq!(snapshot(), original);
    assert_eq!(generation::current(&profile).unwrap(), epoch);
    assert!(!old.exists() && !retired.exists());
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _desktop = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), epoch);
        for path in [
            &control,
            &intent,
            &old,
            &retired,
            &profile.join(PENDING_RESTORE_DIR),
        ] {
            assert!(!path.exists());
        }
        assert_eq!(file_sha256(&active).unwrap(), original[4]);
        assert_eq!(file_sha256(&saved).unwrap(), original[4]);
        assert_eq!(file_sha256(&desktop).unwrap(), original[5]);
        assert_eq!(file_sha256(&other).unwrap(), original[5]);
    }
}
