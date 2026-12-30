//! Actual Windows restore coordinator and ordinary restarts. The
//! separate CLI test exercises a new process for every offline action.
use super::*;
use taomni_profile_locks::windows_private_files::pending_agent_restore::{
    CopyFamily, review_closed_copies,
};

#[test]
#[ignore = "Hosted Windows only with real profile leases, NTFS and two normal restarts"]
fn native_cleaned_copies_stop_before_generation_then_require_a_fresh_review_for_each_family() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let (db, desktop, previous) = staged_fixture(&temp, &profile, true);
    let before = generation::current(&profile).unwrap();
    agent_copies::INTERRUPT_AFTER_CLEANUP.with(|stop| stop.set(true));
    assert_eq!(
        apply_pending_restore(&profile).unwrap_err(),
        "Hosted interruption after intent and staging cleanup"
    );
    let generation = generation::current(&profile).unwrap();
    assert_ne!(generation, before);
    let control = profile.join(JOURNAL_FILE);
    let journal = fs::read(&control).unwrap();
    let parsed: RestoreJournal = serde_json::from_slice(&journal).unwrap();
    assert!(parsed.committed && parsed.profile_generation.as_ref() == Some(&generation));
    let item = parsed
        .entries
        .iter()
        .find(|v| v.path == db && v.existed)
        .unwrap();
    let saved = item.saved.parent().unwrap();
    let id = saved
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let backup = profile.join("backups");
    let record = |kind: &str| backup.join(format!("agent-{kind}-{id}.sha256"));
    let [commit, stage, end] = ["commit", "stage", "cleanup"].map(|kind| {
        let bytes = read_private(&record(kind), 65).unwrap();
        let copy = temp.path().join(format!("outside-{kind}"));
        fs::write(&copy, &bytes).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), bytes);
        assert_eq!(bytes.len(), 65);
        let digest: [u8; 32] = hex::decode(fs::read_to_string(&copy).unwrap().trim())
            .unwrap()
            .try_into()
            .unwrap();
        assert!(
            crate::backup::engine::delete_backup_item(
                &backup,
                record(kind).file_name().unwrap().to_str().unwrap()
            )
            .is_err()
        );
        fs::remove_file(record(kind)).unwrap();
        digest
    });
    assert!(
        crate::backup::engine::list_backups(&backup)
            .unwrap()
            .is_empty()
    );
    let old = saved.join("previous-agent").join(DATABASE);
    let rolling = backup.join("pre_restore_safety_copy").join(DATABASE);
    let snapshot = || [&old, &rolling, &item.saved, &db, &desktop].map(|p| file_sha256(p).unwrap());
    let initial = snapshot();
    assert_eq!(initial[0], previous.unwrap());
    for file in [&old, &rolling] {
        share(file);
    }
    drop(exclusive);
    let blocked = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(blocked.contains("--closed-copies") && blocked.contains("--cleanup-sha256"));
    assert!(!blocked.contains(id) && !blocked.contains(profile.to_str().unwrap()));
    assert_eq!(generation::current(&profile).unwrap(), generation);
    assert_eq!(fs::read(&control).unwrap(), journal);
    assert!(
        review_closed_copies(&profile, commit, stage, end, None, |_, _| panic!(
            "active profile"
        ))
        .is_err()
    );
    drop(mode);
    for family in [CopyFamily::Previous, CopyFamily::Rolling] {
        let mut preview = None;
        review_closed_copies(&profile, commit, stage, end, None, |view, proof| {
            assert_eq!(view.cleared, 2);
            assert!(view.remaining.is_empty());
            assert_eq!(view.numbered.id, id);
            assert_eq!(view.numbered.remaining(), 0);
            preview = Some((view.clone(), proof.to_vec()));
            false
        })
        .unwrap();
        let (view, approval) = preview.unwrap();
        let chosen = view
            .copies
            .iter()
            .find(|v| v.family == family && v.shared_read && v.name == DATABASE)
            .unwrap();
        let changed = review_closed_copies(&profile, commit, stage, end, Some(chosen), |v, raw| {
            v == &view && raw == approval
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            changed.copies.iter().filter(|v| v.shared_read).count(),
            usize::from(family == CopyFamily::Previous)
        );
        assert_eq!(fs::read(&control).unwrap(), journal);
        assert_eq!(snapshot(), initial);
        assert!(!profile.join(PENDING_RESTORE_DIR).exists());
        assert!(!profile.join(RESTORE_INTENT_FILE).exists());
        if family == CopyFamily::Previous {
            let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
            assert!(
                ProfileLease::prepare(&profile, || {})
                    .err()
                    .unwrap()
                    .contains("--closed-copies")
            );
            assert_eq!(generation::current(&profile).unwrap(), generation);
        }
    }
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _ready = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), generation);
        assert!(!control.exists());
        for kind in ["commit", "stage", "cleanup"] {
            assert!(!record(kind).exists());
        }
    }
    assert_eq!(
        OrchestrationStore::open(&db, "after")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
}
