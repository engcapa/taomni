//! Windows runner only. Exercise the actual writer, profile owner,
//! generation changes and preflight on disposable NTFS directories.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Failure {
    Agent,
    Desktop,
    Missing,
    Hole,
    SharedBackup,
    SharedJournal,
    SharedIntent,
}

#[test]
#[ignore = "Hosted NTFS with generation drift, real numbered Agent and desktop copies and two restarts"]
fn native_agent_before_rebinding_every_numbered_copy_needs_its_original_bytes() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for error in [Failure::Agent, Failure::Desktop, Failure::Missing] {
        for replaced in [true, false] {
            check(error, replaced);
        }
    }
}

#[test]
#[ignore = "Hosted NTFS with shared controls, a shared non-Agent member and an unexpectedly occupied absent slot"]
fn native_agent_rollback_inventory_and_private_controls_block_restart_without_cleanup() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for error in [
        Failure::Hole,
        Failure::SharedBackup,
        Failure::SharedJournal,
        Failure::SharedIntent,
    ] {
        check(error, true);
    }
}

fn check(failure: Failure, replaced: bool) {
    let (tmp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let (active, desktop, prior) =
        staged_fixture_in_order(&tmp, &profile, true, failure == Failure::Agent);
    let sentinel = if replaced {
        agent_copies::INTERRUPT_FIRST_FILE.with(|stop| stop.set(true));
        "Hosted interruption after the first file replacement"
    } else {
        agent_copies::INTERRUPT_UNCOMMITTED.with(|stop| stop.set(true));
        "Hosted interruption before file replacement"
    };
    assert_eq!(apply_pending_restore(&profile).unwrap_err(), sentinel);
    let control = profile.join(JOURNAL_FILE);
    let intent = profile.join(RESTORE_INTENT_FILE);
    let pending = profile.join(PENDING_RESTORE_DIR);
    let rolling = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    assert!(!journal.committed);
    assert_eq!(journal.entries.len(), 8);
    let ordinal = |path: &Path| {
        let member = journal.entries.iter().find(|row| row.path == path).unwrap();
        assert!(member.existed);
        member.saved.clone()
    };
    let agent = ordinal(&active);
    let other = ordinal(&desktop);
    let hole = journal
        .entries
        .iter()
        .find(|row| !row.existed)
        .unwrap()
        .saved
        .clone();
    let originals = [&agent, &other].map(|path| fs::read(path).unwrap());
    let epoch = generation::begin_restore(&profile).unwrap();
    assert_ne!(journal.profile_generation.as_ref(), Some(&epoch));
    let selected = if failure == Failure::Agent {
        &agent
    } else {
        &other
    };
    let previous = fs::read(selected).unwrap();
    match failure {
        Failure::Agent | Failure::Desktop => {
            let mut changed = previous.clone();
            let last = changed.last_mut().unwrap();
            *last ^= 1;
            fs::write(selected, changed).unwrap();
        }
        Failure::Missing => fs::remove_file(selected).unwrap(),
        Failure::Hole => write(&hole, b"unrecorded"),
        Failure::SharedBackup => share(&other),
        Failure::SharedJournal => share(&control),
        Failure::SharedIntent => share(&intent),
    }
    let staged = pending.join(agent::ARCHIVE);
    let staged_desktop = pending.join("databases/taomni.db");
    let state = profile.join(".profile-state.json");
    let snapshot = || {
        [
            &control,
            &intent,
            &state,
            &active,
            &desktop,
            &agent,
            &other,
            &hole,
            &staged,
            &staged_desktop,
            &rolling,
        ]
        .map(|path| fs::read(path).ok())
    };
    let before = snapshot();
    drop(exclusive);
    for _ in 0..2 {
        let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
        assert!(!error.contains(profile.to_str().unwrap()));
        assert_eq!(snapshot(), before, "{failure:?}");
        assert_eq!(generation::current(&profile).unwrap(), epoch);
    }
    if !matches!(
        failure,
        Failure::Agent | Failure::Desktop | Failure::Missing
    ) {
        return;
    }
    // Restore the original bytes in this fixture only. This is not an
    // application repair operation or permission to fill an absent slot.
    if failure == Failure::Missing {
        write(selected, &previous);
    } else {
        fs::write(selected, &previous).unwrap();
    }
    drop(ProfileLease::prepare(&profile, || {}).unwrap());
    let next = generation::current(&profile).unwrap();
    assert_ne!(next, epoch);
    assert_ne!(Some(&next), journal.profile_generation.as_ref());
    for _ in 0..2 {
        drop(ProfileLease::prepare(&profile, || {}).unwrap());
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert_eq!([&active, &desktop].map(|p| fs::read(p).unwrap()), originals);
        assert_eq!([&agent, &other].map(|p| fs::read(p).unwrap()), originals);
        assert_eq!(file_sha256(&rolling).unwrap(), *prior.as_ref().unwrap());
        for file in [&control, &intent, &pending, &hole] {
            assert!(!file.exists())
        }
    }
}
