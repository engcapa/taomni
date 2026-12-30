//! Hosted NTFS coverage. Never create legacy descriptors on a real profile.
use super::*;
use remaining::{CopiesReview, CopyFamily, review_pending_copies as review};

fn inspect(root: &Path, pair: Pair) -> (CopiesReview, Vec<u8>) {
    let mut preview = None;
    assert!(
        review(root, pair.0, pair.1, 0, None, None, |view, raw| {
            assert_eq!(view.numbered.id, ID);
            assert_eq!(view.numbered.remaining(), 1);
            assert_eq!(view.remaining.len(), 2);
            assert!(view.remaining.iter().all(|v| v.shared_read));
            assert_eq!(
                view.copies
                    .iter()
                    .map(|m| (m.family, m.name))
                    .collect::<Vec<_>>(),
                [
                    (CopyFamily::Previous, MAIN),
                    (CopyFamily::Rolling, WAL),
                    (CopyFamily::Rolling, MAIN)
                ]
            );
            preview = Some((view.clone(), raw.to_vec()));
            false
        })
        .unwrap()
        .is_none()
    );
    preview.unwrap()
}

fn open_shared(root: &Path) -> (Pair, [PathBuf; 3], PathBuf) {
    let (saved, pair) = start(root);
    let files = [
        saved.join("previous-agent").join(MAIN),
        root.join(PRIOR).join(WAL),
        root.join(PRIOR).join(MAIN),
    ];
    let numbered = saved.join("0");
    for path in files.iter().chain([
        &numbered,
        &root.join(STAGE).join(MAIN),
        &root.join(STAGE).join(OTHER),
    ]) {
        share(path, "*S-1-1-0:R");
    }
    refuse_remaining(root, pair);
    (pair, files, numbered)
}

#[test]
#[ignore = "Hosted Windows only. Two NTFS generations and simultaneous staged and original sharing"]
fn native_pending_copies_preserve_both_generations_and_change_only_one_reviewed_descriptor() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (pair, files, numbered) = open_shared(root);
    let snapshot = || files.each_ref().map(|file| fs::read(file).unwrap());
    let content = snapshot();
    let (first, first_proof) = inspect(root, pair);
    assert!(first.copies.iter().all(|m| m.shared_read));
    let mut changed = [false; 3];
    for i in [2, 0, 1] {
        assert!(
            remaining::review_pending_ordinals(root, pair.0, pair.1, 0, None, None, |_, _| panic!(
                "shared family"
            ))
            .is_err()
        );
        let (view, proof) = inspect(root, pair);
        if i != 2 {
            assert_ne!(first_proof, proof);
            assert!(
                review(
                    root,
                    pair.0,
                    pair.1,
                    0,
                    None,
                    Some(&view.copies[i]),
                    |_, raw| raw == first_proof
                )
                .unwrap()
                .is_none()
            );
        }
        let mut false_size = view.copies[i];
        false_size.bytes += 1;
        assert!(
            review(
                root,
                pair.0,
                pair.1,
                0,
                None,
                Some(&false_size),
                |_, _| panic!("wrong size")
            )
            .unwrap()
            .is_none()
        );
        assert!(
            review(
                root,
                pair.0,
                pair.1,
                0,
                None,
                Some(&view.copies[i]),
                |_, _| false
            )
            .unwrap()
            .is_none()
        );
        let apply = || {
            review(
                root,
                pair.0,
                pair.1,
                0,
                None,
                Some(&view.copies[i]),
                |now, raw| now == &view && raw == proof,
            )
        };
        let result = apply().unwrap().unwrap();
        assert!(apply().unwrap().is_none());
        changed[i] = true;
        assert_eq!(result.numbered, first.numbered);
        assert_eq!(result.remaining, first.remaining);
        for (n, file) in files.iter().enumerate() {
            assert_eq!(result.copies[n].shared_read, !changed[n]);
            assert_eq!(read_private(file, 64).is_ok(), changed[n]);
        }
        assert_eq!(snapshot(), content);
        assert!(read_private(&numbered, 64).is_err());
        assert!(read_private(&root.join(STAGE).join(MAIN), 64).is_err());
    }
    let mut seen = false;
    remaining::review_pending_ordinals(root, pair.0, pair.1, 0, None, None, |view, _| {
        seen = true;
        assert_eq!(view.numbered.remaining(), 1);
        false
    })
    .unwrap();
    assert!(seen);
}

#[test]
#[ignore = "Hosted Windows only. The trusted pair cannot approve a replacement or writable history"]
fn native_pending_copies_reject_replacement_extra_members_writers_and_non_agent_sharing() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for cause in [
        "move",
        "replace",
        "extra",
        "write",
        "companion",
        "witness",
        "prefix",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (mut pair, files, numbered) = open_shared(root);
        let (view, proof) = inspect(root, pair);
        match cause {
            "move" => fs::rename(&files[0], root.join("moved")).unwrap(),
            "replace" => {
                let data = fs::read(&files[2]).unwrap();
                fs::rename(&files[2], root.join("substituted")).unwrap();
                write(&root.join(PRIOR), MAIN, &data);
                share(&files[2], "*S-1-1-0:R");
            }
            "extra" => write(&root.join(PRIOR), "foreign", b"unknown"),
            "write" => share(&files[1], "*S-1-1-0:M"),
            "companion" => share(&root.join(PRIOR).join(OTHER), "*S-1-1-0:R"),
            "witness" => pair.1[3] ^= 1,
            _ => fs::remove_file(root.join(STAGE).join(OTHER)).unwrap(),
        }
        assert!(
            review(
                root,
                pair.0,
                pair.1,
                0,
                None,
                Some(&view.copies[1]),
                |_, raw| {
                    assert_ne!(raw, proof);
                    panic!("invalid set reached consent")
                }
            )
            .is_err(),
            "{cause}"
        );
        assert!(read_private(&numbered, 64).is_err());
        assert!(read_private(&files[1], 64).is_err());
    }
}
