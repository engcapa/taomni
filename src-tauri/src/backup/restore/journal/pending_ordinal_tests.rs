//! Startup must fail on the numbered original even when the entire
//! staging directory is still private. A separate approval for a shared
//! staged primary cannot be inferred from the ordinal decision.
use super::*;
use remaining::review_pending_ordinals;

fn resume(stage_also_shared: bool, generations: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let lock = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let before = generation::current(&profile).unwrap();
    let (agent, desktop, prior) = staged_fixture(&temp, &profile, true);
    let journal = stop(&profile);
    let after = generation::current(&profile).unwrap();
    assert_ne!(after, before);
    let files = records(&profile, &journal);
    let (commit, original) = companion::independently_keep(&temp, &files);
    let entry = journal
        .entries
        .iter()
        .find(|item| item.path == agent && item.existed)
        .unwrap();
    let numbered = &entry.saved;
    let previous = numbered
        .parent()
        .unwrap()
        .join("previous-agent")
        .join(DATABASE);
    let pending = profile.join(PENDING_RESTORE_DIR);
    let stage = pending.join(agent::ARCHIVE);
    let rolling = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    let control = profile.join(JOURNAL_FILE);
    let snapshot = || {
        [
            numbered, &previous, &control, &stage, &rolling, &agent, &desktop, &files[0], &files[1],
        ]
        .map(|file| file_sha256(file).unwrap())
    };
    let initial = snapshot();
    if generations {
        share(&previous);
        share(&rolling);
    }
    if !generations || stage_also_shared {
        share(numbered);
    }
    if stage_also_shared {
        share(&stage);
    }
    drop(lock);
    let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
    if generations {
        assert!(error.contains("--staged-copies"));
    }
    if !generations || stage_also_shared {
        assert!(error.contains("--staged-ordinals"));
    }
    assert!(!error.contains(profile.to_str().unwrap()));
    assert_eq!(snapshot(), initial);
    assert_eq!(generation::current(&profile).unwrap(), after);
    assert!(
        review_pending_ordinals(&profile, commit, original, 0, None, None, |_, _| panic!(
            "busy"
        ))
        .is_err()
    );
    drop(mode);
    if generations {
        for family in [
            remaining::CopyFamily::Previous,
            remaining::CopyFamily::Rolling,
        ] {
            assert!(
                review_pending_ordinals(&profile, commit, original, 0, None, None, |_, _| panic!(
                    "shared copy"
                ))
                .is_err()
            );
            let mut snapshot_review = None;
            remaining::review_pending_copies(
                &profile,
                commit,
                original,
                0,
                None,
                None,
                |v, raw| {
                    assert_eq!(v.numbered.remaining(), usize::from(stage_also_shared));
                    snapshot_review = Some((v.clone(), raw.to_owned()));
                    false
                },
            )
            .unwrap();
            let (preview, witness) = snapshot_review.unwrap();
            let selected = preview
                .copies
                .iter()
                .find(|m| m.family == family && m.name == DATABASE)
                .unwrap();
            assert!(selected.shared_read);
            let changed = remaining::review_pending_copies(
                &profile,
                commit,
                original,
                0,
                None,
                Some(selected),
                |v, raw| v == &preview && raw == witness.as_slice(),
            )
            .unwrap()
            .unwrap();
            assert!(
                changed
                    .copies
                    .iter()
                    .any(|m| m.family == family && m.name == DATABASE && !m.shared_read)
            );
            assert_eq!(changed.remaining, preview.remaining);
            assert_eq!(changed.numbered, preview.numbered);
            assert_eq!(snapshot(), initial);
            assert_eq!(generation::current(&profile).unwrap(), after);
            if family == remaining::CopyFamily::Previous {
                let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
                let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
                assert!(error.contains("--staged-copies"));
                assert_eq!(snapshot(), initial);
            }
        }
    }
    if !generations || stage_also_shared {
        assert!(
            remaining::review(&profile, commit, original, None, |_, _| panic!(
                "ordinal still shared"
            ))
            .is_err()
        );
        let mut saved = None;
        review_pending_ordinals(&profile, commit, original, 0, None, None, |view, proof| {
            assert_eq!(view.previous_files, 1);
            assert_eq!(view.numbered.guarded_files, 1);
            assert_eq!(view.numbered.remaining(), 1);
            assert_eq!(view.remaining.len(), 2);
            assert_eq!(
                view.remaining.iter().filter(|v| v.shared_read).count(),
                usize::from(stage_also_shared)
            );
            saved = Some((view.clone(), proof.to_vec()));
            false
        })
        .unwrap();
        let (view, proof) = saved.unwrap();
        let member = view
            .numbered
            .members
            .iter()
            .find(|m| m.name == DATABASE)
            .unwrap();
        assert_eq!(member.bytes, fs::metadata(numbered).unwrap().len());
        assert_eq!(
            member.ordinal.to_string(),
            numbered.file_name().unwrap().to_str().unwrap()
        );
        let apply = || {
            review_pending_ordinals(
                &profile,
                commit,
                original,
                0,
                None,
                Some(member),
                |candidate, witness| candidate == &view && witness == proof.as_slice(),
            )
            .unwrap()
        };
        let applied = apply().unwrap();
        assert_eq!(applied.numbered.remaining(), 0);
        assert_eq!(applied.remaining, view.remaining);
        assert!(apply().is_none());
        assert_eq!(snapshot(), initial);
        assert!(read_private(numbered, member.bytes as usize).is_ok());
        if stage_also_shared {
            {
                let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
                let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
                assert!(error.contains("--agent-staged-remainder"));
                assert_eq!(generation::current(&profile).unwrap(), after);
                assert_eq!(snapshot(), initial);
            }
            let mut review = None;
            remaining::review(&profile, commit, original, None, |row, bytes| {
                assert!(row.change);
                assert_ne!(bytes, proof);
                review = Some((row.clone(), bytes.to_vec()));
                false
            })
            .unwrap();
            let (row, token) = review.unwrap();
            let receipt =
                remaining::review(&profile, commit, original, Some(&row), |current, raw| {
                    current == &row && raw == token.as_slice()
                })
                .unwrap()
                .unwrap();
            assert!(!receipt.change);
            assert_eq!(snapshot(), initial);
        }
    }
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _live = ProfileLease::prepare(&profile, || {}).unwrap();
        assert!(!control.exists() && !pending.exists());
        assert!(!profile.join(RESTORE_INTENT_FILE).exists());
        assert!(files.iter().all(|file| file.exists()));
        assert_eq!(generation::current(&profile).unwrap(), after);
    }
    drop(_mode);
    assert_eq!(file_sha256(&previous).unwrap(), prior.unwrap());
    assert!(
        review_pending_ordinals(&profile, commit, original, 0, None, None, |_, _| panic!(
            "already cleared"
        ))
        .is_err()
    );
    assert_eq!(
        OrchestrationStore::open(&agent, "verified")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
}

#[test]
#[ignore = "Hosted Windows only. Direct restore, real NTFS copies, protected restart and separately shared staging"]
fn native_pending_ordinal_restart_waits_for_the_original_member_and_each_staged_approval() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    resume(false, false);
    resume(true, false);
}

#[test]
#[ignore = "Hosted Windows only. Two original generations, separate reviews and protected journal before restart"]
fn native_pending_copies_require_both_generations_before_an_ordinal_and_staged_approval() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    resume(false, true);
    resume(true, true);
}
