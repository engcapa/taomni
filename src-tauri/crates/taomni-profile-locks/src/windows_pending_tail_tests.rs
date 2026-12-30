//! Isolated Windows NTFS cases for the direct cleanup and the separate
//! owner operation. The real restore producer is covered in the core suite.
use super::*;
use remaining::{TailPrimary, TailReview, review_tail};

fn witness(root: &Path, kind: &str, digest: [u8; 32]) {
    write(
        &root.join("backups"),
        &format!("agent-{kind}-{ID}.sha256"),
        format!("{}\n", hex::encode(digest)).as_bytes(),
    );
}

fn issue(root: &Path) -> (PathBuf, Pair, remaining::Direct) {
    let (saved, prepared, control, _) = established(root);
    let (id, stage, handoff) = prepared.finish_direct(root, &control).unwrap();
    assert_eq!(id, ID);
    let commit = Sha256::digest(&control).into();
    (saved, (commit, stage), handoff.unwrap())
}

fn stopped(root: &Path) -> (PathBuf, Pair, [u8; 32]) {
    let (saved, pair, direct) = issue(root);
    witness(root, "commit", pair.0);
    witness(root, "stage", pair.1);
    fs::remove_file(root.join(INTENT)).unwrap();
    let mut tail = None;
    assert!(
        direct
            .finish_cleanup(|id, step, record| {
                assert_eq!((id, step), (ID, 1));
                assert!(tail.replace(record).is_none());
                Err(std::io::Error::other("hosted stop"))
            })
            .is_err()
    );
    let record = tail.unwrap();
    assert!(![pair.0, pair.1, [0; 32]].contains(&record));
    assert!(!root.join(STAGE).join(OTHER).exists());
    assert!(root.join(STAGE).join(MAIN).is_file());
    (saved, pair, record)
}

fn current(root: &Path, pair: Pair, proof: [u8; 32]) -> (TailReview, Vec<u8>) {
    let mut row = None;
    let result = review_tail(
        root,
        pair.0,
        pair.1,
        proof,
        1,
        TailPrimary::Agent,
        None,
        |actual, snapshot| {
            row = Some((actual.clone(), snapshot.to_vec()));
            false
        },
    )
    .unwrap();
    assert!(result.is_none());
    row.unwrap()
}

#[test]
#[ignore = "Hosted Windows NTFS only. Never retire a substituted, extra or unauthorized file"]
fn native_pending_tail_direct_cleanup_uses_the_original_handles_and_stops_before_unproved_deletions()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue_number in 0..9 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (_, pair, direct) = issue(root);
        let stage = root.join(STAGE);
        let sentinel = temp.path().join("outside");
        fs::write(&sentinel, b"untouched").unwrap();
        if issue_number != 0 {
            fs::remove_file(root.join(INTENT)).unwrap();
        }
        if issue_number != 1 {
            witness(root, "commit", pair.0);
        }
        if issue_number != 2 {
            witness(
                root,
                "stage",
                if issue_number == 3 { [3; 32] } else { pair.1 },
            );
        }
        match issue_number {
            4 => write(&stage, "unknown", b"keep"),
            5 => write(root, INTENT, b"{}"),
            6 => {
                // A directory reparse point can be installed as an
                // unselected sibling. Never enumerate or follow it.
                let outside = temp.path().join("outside-dir");
                fs::create_dir(&outside).unwrap();
                fs::write(outside.join("never"), b"keep").unwrap();
                std::os::windows::fs::symlink_dir(&outside, stage.join("unlisted")).unwrap();
            }
            7 => share(
                &root
                    .join("backups")
                    .join(format!("agent-stage-{ID}.sha256")),
                "*S-1-1-0:R",
            ),
            _ => {}
        }
        let mut observed = false;
        let result = direct.finish_cleanup(|_, _, _| {
            assert_eq!(issue_number, 8);
            assert!(!observed);
            observed = true;
            assert!(fs::rename(stage.join(MAIN), temp.path().join("stolen")).is_err());
            write(&stage, "new-file", b"keep");
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(observed, issue_number == 8);
        assert_eq!(fs::read(stage.join(MAIN)).unwrap(), b"staged");
        assert_eq!(stage.join(OTHER).exists(), issue_number != 8);
        assert_eq!(fs::read(&sentinel).unwrap(), b"untouched");
        match issue_number {
            4 => assert_eq!(fs::read(stage.join("unknown")).unwrap(), b"keep"),
            6 => {
                assert_eq!(
                    fs::read(temp.path().join("outside-dir/never")).unwrap(),
                    b"keep"
                );
                // Remove just the link in the disposable fixture.
                fs::remove_dir(stage.join("unlisted")).unwrap();
            }
            8 => assert_eq!(fs::read(stage.join("new-file")).unwrap(), b"keep"),
            _ => {}
        }
        assert!(root.join(CONTROL).exists());
    }
}

#[test]
#[ignore = "Hosted Windows NTFS only. Recheck every current object, original identity, pairing and DACL"]
fn native_pending_tail_rejects_reused_proofs_equal_byte_replacements_and_writable_or_ambiguous_history()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue_number in 0..14 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, pair, proof) = stopped(root);
        let stage = root.join(STAGE);
        let target = stage.join(MAIN);
        let clean = current(root, pair, proof).0;
        assert!(!clean.row.change);
        assert_eq!(
            (
                clean.row.staged_files,
                clean.row.numbered_files,
                clean.row.previous_files
            ),
            (2, 3, 1)
        );
        share(&target, "*S-1-1-0:R");
        let (review, token) = current(root, pair, proof);
        assert!(review.row.change);
        refuse_remaining(root, pair);
        for step in [0, 2, 3, usize::MAX] {
            assert!(
                review_tail(
                    root,
                    pair.0,
                    pair.1,
                    proof,
                    step,
                    TailPrimary::Agent,
                    None,
                    |_, _| panic!("order")
                )
                .is_err()
            );
        }
        let mut changed = review.clone();
        changed.cleared = 2;
        assert!(
            review_tail(
                root,
                pair.0,
                pair.1,
                proof,
                1,
                TailPrimary::Agent,
                Some(&changed),
                |_, _| panic!("stale")
            )
            .unwrap()
            .is_none()
        );
        assert!(
            review_tail(
                root,
                pair.0,
                pair.1,
                proof,
                1,
                TailPrimary::Sessions,
                None,
                |_, _| panic!("removed")
            )
            .is_err()
        );
        let replace = |path: PathBuf| {
            let content = fs::read(&path).unwrap();
            fs::rename(&path, temp.path().join("original")).unwrap();
            write_private_atomic(&path, &content, false).unwrap();
        };
        match issue_number {
            0 => {
                replace(target.clone());
                share(&target, "*S-1-1-0:R");
            }
            1 => replace(saved.join("4")),
            2 => replace(saved.join("previous-agent").join(MAIN)),
            3 => replace(root.join(PRIOR).join(OTHER)),
            4 => replace(root.join(MAIN)),
            5 => replace(root.join(OTHER)),
            6 => replace(root.join(STATE)),
            7 => replace(root.join(CONTROL)),
            8 => write(&stage, OTHER, b"staged"),
            9 => share(&target, "*S-1-1-0:M"),
            10 => write(root, INTENT, b"{}"),
            11 => write(root, WAL, b"new sidecar"),
            12 => fs::hard_link(&target, temp.path().join("alias")).unwrap(),
            _ => write(&root.join(".pending_restore"), "extra", b"keep"),
        }
        assert!(
            review_tail(
                root,
                pair.0,
                pair.1,
                proof,
                1,
                TailPrimary::Agent,
                None,
                |_, _| panic!("unsafe")
            )
            .is_err()
        );
        assert!(
            review_tail(
                root,
                pair.0,
                pair.1,
                proof,
                1,
                TailPrimary::Agent,
                Some(&review),
                |_, p| p == token.as_slice()
            )
            .is_err()
        );
        assert!(read_private(&target, 64).is_err());
        assert!(root.join(CONTROL).exists());
        assert_eq!(stage.join(OTHER).exists(), issue_number == 8);
        assert_eq!(root.join(INTENT).exists(), issue_number == 10);
    }
}
