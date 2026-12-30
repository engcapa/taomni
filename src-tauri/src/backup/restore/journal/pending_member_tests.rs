//! Real direct restore, interrupted cleanup, two trusted records,
//! an offline review, then ordinary startup. Windows hosted only.
use super::*;
use taomni_profile_locks::windows_private_files::{
    pending_agent_restore as remaining, read_private, review_closed_agent_member,
};

#[path = "pending_companion_tests.rs"]
mod companion;

#[path = "pending_group_tests.rs"]
mod group;

#[path = "pending_ordinal_tests.rs"]
mod ordinal;

fn stop(profile: &Path) -> RestoreJournal {
    interrupt_at_pending(profile, 8)
}

fn interrupt_at_pending(profile: &Path, expected: usize) -> RestoreJournal {
    agent_copies::INTERRUPT_AFTER_INTENT.with(|flag| flag.set(true));
    assert_eq!(
        apply_pending_restore(profile).unwrap_err(),
        "Hosted interruption after intent removal"
    );
    assert!(!profile.join(RESTORE_INTENT_FILE).exists());
    assert!(profile.join(PENDING_RESTORE_DIR).is_dir());
    let journal: RestoreJournal =
        serde_json::from_slice(&fs::read(profile.join(JOURNAL_FILE)).unwrap()).unwrap();
    assert!(journal.committed && journal.entries.len() == expected);
    journal
}

fn records(profile: &Path, journal: &RestoreJournal) -> [PathBuf; 2] {
    let folder = journal.entries[0].saved.parent().unwrap();
    let id = folder
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    ["commit", "stage"].map(|kind| {
        profile
            .join("backups")
            .join(format!("agent-{kind}-{id}.sha256"))
    })
}

#[test]
#[ignore = "Hosted Windows only with NTFS, original SQLite archives, owner leases and ordinary restart"]
fn native_agent_staged_remainder_preserves_both_records_and_protects_only_after_owner_review() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for previous in [false, true] {
        run_pending(previous);
    }
}

fn run_pending(previous: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let before = generation::current(&profile).unwrap();
    let (path, desktop, prior) = staged_fixture(&temp, &profile, previous);
    let journal = stop(&profile);
    let next = generation::current(&profile).unwrap();
    assert_ne!(next, before);
    assert_eq!(journal.profile_generation.as_ref(), Some(&next));
    let receipts = records(&profile, &journal);
    let backups = profile.join("backups");
    let isolated = temp.path().join("separate");
    fs::create_dir(&isolated).unwrap();
    // Take a copy from the original producer. Neither value comes
    // from the surviving files after permissions have changed.
    let [commit, record] = receipts.each_ref().map(|file| {
        let name = file.file_name().unwrap().to_str().unwrap();
        let copy = isolated.join(name);
        fs::copy(file, &copy).unwrap();
        let raw = read_private(file, 65).unwrap();
        assert_eq!(raw.len(), 65);
        assert_eq!(raw, fs::read(&copy).unwrap());
        assert!(crate::backup::engine::delete_backup_item(&backups, name).is_err());
        assert_eq!(read_private(file, 65).unwrap(), raw);
        let digest: [u8; 32] = hex::decode(fs::read_to_string(copy).unwrap().trim())
            .unwrap()
            .try_into()
            .unwrap();
        digest
    });
    assert_ne!(commit, record);
    assert!(
        crate::backup::engine::list_backups(&backups)
            .unwrap()
            .is_empty()
    );
    let control = profile.join(JOURNAL_FILE);
    let bytes = fs::read(&control).unwrap();
    assert_eq!(hex::encode(commit), file_sha256(&control).unwrap());
    let pending = profile.join(PENDING_RESTORE_DIR);
    let stage = pending.join(agent::ARCHIVE);
    let other = pending.join("databases/taomni.db");
    let rolling = backups.join("pre_restore_safety_copy");
    let folder = journal.entries[0].saved.parent().unwrap();
    let snapshot = || {
        [
            path.clone(),
            desktop.clone(),
            stage.clone(),
            other.clone(),
            control.clone(),
            journal.entries[0].saved.clone(),
            journal.entries[4].saved.clone(),
            rolling.join(DATABASE),
            rolling.join("taomni.db"),
            receipts[0].clone(),
            receipts[1].clone(),
        ]
        .map(|p| file_sha256(&p).unwrap())
    };
    let original = snapshot();
    share(&stage);
    drop(exclusive);
    let message = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(message.contains("--agent-staged-remainder"));
    assert!(!message.contains(&hex::encode(record)));
    assert_eq!(generation::current(&profile).unwrap(), next);
    assert_eq!(fs::read(&control).unwrap(), bytes);
    assert_eq!(snapshot(), original);
    assert!(remaining::review(&profile, commit, record, None, |_, _| panic!("active")).is_err());
    drop(mode);
    assert!(review_closed_agent_member(&profile, commit, None, |_, _, _, _| panic!()).is_err());
    assert!(review_published_agent_member(&profile, None, |_, _, _, _| panic!()).is_err());
    let staged_bytes = fs::metadata(&stage).unwrap().len();
    let mut approved = None;
    remaining::review(&profile, commit, record, None, |row, proof| {
        assert!(row.change);
        assert_eq!(row.bytes, staged_bytes);
        assert_eq!(row.staged_files, 2);
        assert_eq!(row.numbered_files, 2);
        assert_eq!(row.previous_files, usize::from(previous));
        approved = Some((row.clone(), proof.to_vec()));
        false
    })
    .unwrap();
    let (selection, ticket) = approved.unwrap();
    assert_eq!(snapshot(), original);
    assert!(
        remaining::review(&profile, commit, record, Some(&selection), |_, _| false)
            .unwrap()
            .is_none()
    );
    let after = remaining::review(&profile, commit, record, Some(&selection), |_, proof| {
        proof == ticket
    })
    .unwrap()
    .unwrap();
    assert!(!after.change);
    assert_eq!(snapshot(), original);
    assert!(pending.exists() && !profile.join(RESTORE_INTENT_FILE).exists());
    assert!(
        remaining::review(&profile, commit, record, Some(&selection), |_, _| panic!(
            "replay"
        ))
        .unwrap()
        .is_none()
    );
    // A private retry must not depend on either digest file, republish the
    // record or need explicit offline permission to restore the data.
    for file in &receipts {
        fs::remove_file(file).unwrap();
    }
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _ready = ProfileLease::prepare(&profile, || {}).unwrap();
        assert!(!control.exists() && !pending.exists());
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert!(receipts.iter().all(|p| !p.exists()));
    }
    assert_eq!(
        OrchestrationStore::open(&path, "checked")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
    if let Some(hash) = prior {
        assert_eq!(
            file_sha256(&folder.join("previous-agent").join(DATABASE)).unwrap(),
            hash
        );
    }
}

#[test]
#[ignore = "Hosted Windows only with a private pre-upgrade interruption and ordinary recovery"]
fn native_agent_private_pending_restart_does_not_require_digests_or_all_original_staging_files() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for partial in [false, true] {
        let (temp, profile) = root();
        let owner = ProfileRoot::prepare(&profile).unwrap();
        let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
        let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
        let (active, _, _) = staged_fixture(&temp, &profile, false);
        let journal = stop(&profile);
        let receipts = records(&profile, &journal);
        for file in &receipts {
            fs::remove_file(file).unwrap();
        }
        let pending = profile.join(PENDING_RESTORE_DIR);
        if partial {
            fs::remove_file(pending.join(agent::ARCHIVE)).unwrap();
        }
        let next = generation::current(&profile).unwrap();
        drop(exclusive);
        let _ready = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert!(!profile.join(JOURNAL_FILE).exists() && !pending.exists());
        assert!(receipts.iter().all(|p| !p.exists()));
        assert_eq!(
            OrchestrationStore::open(&active, "before-upgrade")
                .unwrap()
                .max_concurrent_slots(),
            7
        );
    }
}

#[test]
#[ignore = "Hosted Windows only. An inaccessible staged role must preserve the original journal and every other file"]
fn native_agent_unknown_stage_history_never_causes_a_new_witness_or_cleanup_on_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let (active, desktop, _) = staged_fixture(&temp, &profile, true);
    let journal = stop(&profile);
    let [one, two] = records(&profile, &journal);
    fs::remove_file(&two).unwrap();
    let control = profile.join(JOURNAL_FILE);
    let stage = profile.join(PENDING_RESTORE_DIR);
    let target = stage.join(agent::ARCHIVE);
    let other = stage.join("databases/taomni.db");
    let keep =
        || [&other, &target, &active, &desktop, &control, &one].map(|p| file_sha256(p).unwrap());
    let bytes = keep();
    let epoch = generation::current(&profile).unwrap();
    share(&other);
    drop(exclusive);
    for _ in 0..2 {
        let message = ProfileLease::prepare(&profile, || {}).err().unwrap();
        assert!(message.contains("--agent-staged-remainder"));
        assert!(!message.contains(other.to_str().unwrap()));
        assert_eq!(keep(), bytes);
        assert_eq!(generation::current(&profile).unwrap(), epoch);
        assert!(!two.exists());
        assert!(!profile.join(RESTORE_INTENT_FILE).exists());
    }
}

#[path = "pending_tail_tests.rs"]
mod tail;
