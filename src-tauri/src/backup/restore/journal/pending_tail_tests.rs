//! The native producer must reach these states through its original,
//! authorized cleanup. Never synthesize a history from the resulting files.
use super::*;
use remaining::{TailPrimary, TailReview, review_tail};

type Digest = [u8; 32];

fn receipt_copy(root: &Path, location: &Path) -> Digest {
    let copy = root.join(location.file_name().unwrap());
    fs::copy(location, &copy).unwrap();
    let bytes = fs::read(copy).unwrap();
    assert_eq!(bytes, read_private(location, 65).unwrap());
    assert_eq!(bytes.len(), 65);
    assert_eq!(bytes[64], b'\n');
    hex::decode(&bytes[..64]).unwrap().try_into().unwrap()
}

fn with_confirm(
    profile: &Path,
    records: [Digest; 3],
    removed: usize,
    role: TailPrimary,
    approval: Option<&TailReview>,
    confirm: impl FnOnce(&TailReview, &[u8]) -> bool,
) -> std::io::Result<Option<TailReview>> {
    review_tail(
        profile, records[0], records[1], records[2], removed, role, approval, confirm,
    )
}

fn interrupted(count: usize, removed: usize, role: TailPrimary, previous: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let lease = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let before = generation::current(&profile).unwrap();
    let (path, desktop, prior) = staged_databases(&temp, &profile, previous, previous, count == 3);
    pending_stage::STOP_AFTER_PREFIX.with(|slot| slot.set(removed));
    let err = apply_pending_restore(&profile).unwrap_err();
    assert!(err.contains("verified staging cleanup"));
    assert_eq!(pending_stage::STOP_AFTER_PREFIX.with(|slot| slot.get()), 0);
    let after = generation::current(&profile).unwrap();
    assert_ne!(before, after);
    let journal_path = profile.join(JOURNAL_FILE);
    let intent = profile.join(RESTORE_INTENT_FILE);
    let journal: RestoreJournal =
        serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
    assert!(journal.committed && !intent.exists());
    assert_eq!(journal.profile_generation.as_ref(), Some(&after));
    assert_eq!(journal.entries.len(), count * 4);
    let numbered = journal.entries[0].saved.parent().unwrap();
    let id = numbered
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let [commit, full] = records(&profile, &journal);
    let prefix = |n| {
        profile
            .join("backups")
            .join(format!("agent-stage-tail-{id}-{n}.sha256"))
    };
    let tail = prefix(removed);
    assert!(prefix(1).is_file());
    assert_eq!(prefix(2).exists(), removed == 2);
    let custody = temp.path().join("original-records");
    fs::create_dir(&custody).unwrap();
    let actual = [&commit, &full, &tail].map(|location| receipt_copy(&custody, location));
    assert_ne!(actual[0], actual[1]);
    assert!(!actual[..2].contains(&actual[2]));
    let pending = profile.join(PENDING_RESTORE_DIR);
    let databases = pending.join("databases");
    let target = databases.join(role.name());
    let bytes = fs::metadata(&target).unwrap().len() as usize;
    assert!(bytes > 0);
    assert_eq!(fs::read_dir(&databases).unwrap().count(), count - removed);
    assert!(!databases.join("notes.db").exists());
    assert!(databases.join(DATABASE).is_file());
    assert_eq!(databases.join("taomni.db").exists(), count - removed == 2);
    let rolling = profile.join("backups/pre_restore_safety_copy");
    let mut files = vec![
        journal_path.clone(),
        path.clone(),
        desktop,
        profile.join("notes.db"),
        profile.join("vault.db"),
        commit.clone(),
        full.clone(),
        tail.clone(),
        databases.join(DATABASE),
    ];
    for entry in journal.entries.iter().filter(|e| e.existed) {
        files.push(entry.saved.clone());
        files.push(rolling.join(entry.path.file_name().unwrap()));
    }
    if count - removed == 2 {
        files.push(databases.join("taomni.db"));
    }
    if previous {
        files.push(numbered.join("previous-agent").join(DATABASE));
    }
    if removed == 2 {
        files.push(prefix(1));
    }
    let observe = || {
        files
            .iter()
            .map(|p| file_sha256(p).unwrap())
            .collect::<Vec<_>>()
    };
    let hashes = observe();
    share(&target);
    assert!(
        Directory::open(&databases)
            .unwrap()
            .member(&target)
            .is_err()
    );
    drop(lease);
    for _ in 0..2 {
        let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
        assert!(error.contains("--staged-tail") && error.contains("--cleared"));
        assert!(!error.contains(target.to_str().unwrap()));
        assert_eq!(generation::current(&profile).unwrap(), after);
        assert_eq!(observe(), hashes);
    }
    assert!(
        with_confirm(&profile, actual, removed, role, None, |_, _| panic!(
            "desktop active"
        ))
        .is_err()
    );
    drop(mode);
    assert!(
        remaining::review(&profile, actual[0], actual[1], None, |_, _| panic!(
            "complete package"
        ))
        .is_err()
    );
    assert!(
        remaining::review_companion(
            &profile,
            actual[0],
            actual[1],
            remaining::Companion::Sessions,
            None,
            |_, _| panic!("complete group")
        )
        .is_err()
    );
    for position in 0..3 {
        let mut fake = actual;
        fake[position] = [43; 32];
        assert!(
            with_confirm(&profile, fake, removed, role, None, |_, _| panic!(
                "bad provenance"
            ))
            .is_err()
        );
    }
    if removed == 2 {
        let mut stale = actual;
        stale[2] = receipt_copy(&custody, &prefix(1));
        assert_ne!(stale[2], actual[2]);
        assert!(
            with_confirm(&profile, stale, removed, role, None, |_, _| panic!(
                "earlier prefix"
            ))
            .is_err()
        );
    }
    let other = if role == TailPrimary::Agent {
        TailPrimary::Sessions
    } else {
        TailPrimary::Agent
    };
    assert!(
        with_confirm(&profile, actual, removed, other, None, |_, _| panic!(
            "wrong role"
        ))
        .is_err()
    );
    let mut checked = None;
    assert!(
        with_confirm(&profile, actual, removed, role, None, |row, proof| {
            checked = Some((row.clone(), proof.to_vec()));
            false
        })
        .unwrap()
        .is_none()
    );
    let (row, proof) = checked.unwrap();
    assert_eq!((row.member, row.cleared), (role, removed));
    assert_eq!((row.row.id.as_str(), row.row.bytes), (id, bytes as u64));
    assert_eq!(row.row.staged_files, count);
    assert_eq!(row.row.numbered_files, count);
    assert_eq!(row.row.previous_files, usize::from(previous));
    assert!(row.row.change);
    assert!(
        with_confirm(&profile, actual, removed, role, Some(&row), |_, _| false)
            .unwrap()
            .is_none()
    );
    assert!(
        Directory::open(&databases)
            .unwrap()
            .member(&target)
            .is_err()
    );
    assert_eq!(observe(), hashes);
    let result = with_confirm(
        &profile,
        actual,
        removed,
        role,
        Some(&row),
        |view, evidence| view == &row && evidence == proof.as_slice(),
    )
    .unwrap()
    .unwrap();
    assert!(!result.row.change);
    assert!(
        Directory::open(&databases)
            .unwrap()
            .member(&target)
            .unwrap()
    );
    assert!(
        with_confirm(&profile, actual, removed, role, Some(&row), |_, _| panic!(
            "replay"
        ))
        .unwrap()
        .is_none()
    );
    assert_eq!(observe(), hashes);
    assert!(!intent.exists() && pending.exists() && journal_path.exists());
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _active = ProfileLease::prepare(&profile, || {}).unwrap();
        assert!(!pending.exists() && !journal_path.exists() && !intent.exists());
        assert_eq!(generation::current(&profile).unwrap(), after);
        assert!(commit.is_file() && full.is_file() && tail.is_file());
    }
    drop(_mode);
    assert!(
        with_confirm(&profile, actual, removed, role, None, |_, _| panic!(
            "cleaned"
        ))
        .is_err()
    );
    if let Some(hash) = prior {
        assert_eq!(
            file_sha256(&numbered.join("previous-agent").join(DATABASE)).unwrap(),
            hash
        );
    }
    assert_eq!(
        OrchestrationStore::open(&path, "checked")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
}

#[test]
#[ignore = "Hosted Windows NTFS with the original restore, independent custody, real DACL and startup"]
fn native_pending_tail_requires_the_actual_order_and_three_records_before_a_single_owner_change() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for (count, cleared, role, prior) in [
        (2, 1, TailPrimary::Agent, false),
        (3, 1, TailPrimary::Agent, true),
        (3, 1, TailPrimary::Sessions, false),
        (3, 2, TailPrimary::Agent, true),
    ] {
        interrupted(count, cleared, role, prior);
    }
}

#[test]
#[ignore = "Hosted Windows only. Complete direct cleanup and normal restart must not depend on optional hashes"]
fn native_pending_tail_normal_cleanup_never_keeps_a_private_package_or_uses_a_record_on_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for count in [2usize, 3] {
        let (temp, profile) = root();
        let owner = ProfileRoot::prepare(&profile).unwrap();
        let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
        let lease = ProfileRestoreLease::try_acquire(&owner).unwrap();
        let before = generation::current(&profile).unwrap();
        let (active, _, _) = staged_databases(&temp, &profile, true, false, count == 3);
        apply_pending_restore(&profile).unwrap();
        let epoch = generation::current(&profile).unwrap();
        assert_ne!(before, epoch);
        for name in [JOURNAL_FILE, RESTORE_INTENT_FILE, PENDING_RESTORE_DIR] {
            assert!(!profile.join(name).exists());
        }
        let paths = fs::read_dir(profile.join("backups"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("agent-stage-tail-")
            })
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), count - 1);
        for p in paths {
            assert_eq!(read_private(&p, 65).unwrap().len(), 65);
            // Simulate the holder moving only the optional files to custody.
            fs::rename(&p, temp.path().join(p.file_name().unwrap())).unwrap();
        }
        drop(lease);
        let _service = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), epoch);
        assert_eq!(
            OrchestrationStore::open(&active, "checked")
                .unwrap()
                .max_concurrent_slots(),
            7
        );
    }
}

#[test]
#[ignore = "Hosted Windows. Optional record failure must not overwrite a file, mint proof or roll back"]
fn native_pending_tail_collisions_leave_preexisting_records_and_the_committed_data_untouched() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let lease = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let before = generation::current(&profile).unwrap();
    let (active, _, _) = staged_databases(&temp, &profile, true, false, true);
    pending_stage::COLLIDE_PREFIX.with(|flag| flag.set(true));
    apply_pending_restore(&profile).unwrap();
    assert!(!pending_stage::COLLIDE_PREFIX.with(|flag| flag.get()));
    let epoch = generation::current(&profile).unwrap();
    assert_ne!(before, epoch);
    for name in [JOURNAL_FILE, RESTORE_INTENT_FILE, PENDING_RESTORE_DIR] {
        assert!(!profile.join(name).exists());
    }
    let mut kept = 0;
    for entry in fs::read_dir(profile.join("backups")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.starts_with("agent-stage-tail-") {
            kept += 1;
            let raw = read_private(&path, 65).unwrap();
            if name.ends_with("-1.sha256") {
                assert_eq!(raw, b"existing");
            } else {
                assert!(name.ends_with("-2.sha256"));
                assert_eq!(raw.len(), 65);
            }
        }
    }
    assert_eq!(kept, 2);
    drop(lease);
    let _service = ProfileLease::prepare(&profile, || {}).unwrap();
    assert_eq!(generation::current(&profile).unwrap(), epoch);
    assert_eq!(
        OrchestrationStore::open(&active, "checked")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
}
