//! Disposable NTFS only. Keep the original files and journal throughout.
use super::*;
use remaining::{CopiesReview, review_closed_copies as review};

type Records = [[u8; 32]; 3];

fn completed(root: &Path) -> (PathBuf, Records, [u8; 32]) {
    let (saved, prepared, journal, _) = established(root);
    let (id, stage, direct) = prepared.finish_direct(root, &journal).unwrap();
    assert_eq!(id, ID);
    let commit = Sha256::digest(&journal).into();
    for (kind, value) in [("commit", commit), ("stage", stage)] {
        write(
            &root.join("backups"),
            &format!("agent-{kind}-{ID}.sha256"),
            format!("{}\n", hex::encode(value)).as_bytes(),
        );
    }
    fs::remove_file(root.join(INTENT)).unwrap();
    let mut partial = None;
    let (result, cleanup) = direct
        .unwrap()
        .finish_recorded(|item, n, digest| {
            assert_eq!((item, n), (ID, 1));
            assert!(partial.replace(digest).is_none());
            Ok(())
        })
        .unwrap();
    assert_eq!(result, ID);
    assert!(!root.join(".pending_restore").exists());
    assert!(!root.join(INTENT).exists());
    assert_eq!(fs::read(root.join(CONTROL)).unwrap(), journal);
    assert_ne!(Some(cleanup), partial);
    (saved, [commit, stage, cleanup], partial.unwrap())
}

fn inspect(root: &Path, [commit, stage, cleanup]: Records) -> (CopiesReview, Vec<u8>) {
    let mut result = None;
    let applied = review(root, commit, stage, cleanup, None, |view, proof| {
        assert_eq!(view.cleared, 2);
        assert_eq!(view.numbered.id, ID);
        assert!(view.remaining.is_empty());
        assert_eq!(view.copies.len(), 3);
        result = Some((view.clone(), proof.to_vec()));
        false
    })
    .unwrap();
    assert!(applied.is_none());
    result.unwrap()
}

#[test]
#[ignore = "Hosted Windows NTFS only with an approved direct cleanup and two independent copy generations"]
fn native_cleaned_copies_pin_all_three_records_and_narrow_only_one_generation() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, keys, prefix) = completed(root);
    let [commit, stage, cleanup] = keys;
    let files = [
        saved.join("previous-agent").join(MAIN),
        root.join(PRIOR).join(WAL),
        root.join(PRIOR).join(MAIN),
    ];
    for path in files.iter().chain([&saved.join("0")]) {
        share(path, "*S-1-1-0:R");
    }
    let initial = files.each_ref().map(|p| fs::read(p).unwrap());
    for incorrect in [
        [commit, stage, prefix],
        [stage, commit, cleanup],
        [commit, [0; 32], cleanup],
        [commit, stage, stage],
    ] {
        assert!(
            review(
                root,
                incorrect[0],
                incorrect[1],
                incorrect[2],
                None,
                |_, _| panic!()
            )
            .is_err()
        );
    }
    assert!(
        remaining::review_pending_copies(
            root,
            commit,
            stage,
            1,
            Some(prefix),
            None,
            |_, _| panic!()
        )
        .is_err()
    );
    let (first, old) = inspect(root, keys);
    assert!(first.copies.iter().all(|file| file.shared_read));
    for n in [2, 1, 0] {
        let (view, proof) = inspect(root, keys);
        if n != 2 {
            assert_ne!(proof, old);
            assert!(
                review(
                    root,
                    commit,
                    stage,
                    cleanup,
                    Some(&view.copies[n]),
                    |_, evidence| evidence == old
                )
                .unwrap()
                .is_none()
            );
        }
        let after = review(
            root,
            commit,
            stage,
            cleanup,
            Some(&view.copies[n]),
            |v, evidence| *v == view && evidence == proof,
        )
        .unwrap()
        .unwrap();
        assert_eq!(after.copies.iter().filter(|row| row.shared_read).count(), n);
        assert_eq!(after.numbered.remaining(), 1);
        assert_eq!(after, inspect(root, keys).0);
        assert_eq!(files.each_ref().map(|p| fs::read(p).unwrap()), initial);
        assert!(
            review(
                root,
                commit,
                stage,
                cleanup,
                Some(&view.copies[n]),
                |_, _| panic!("replay")
            )
            .unwrap()
            .is_none()
        );
    }
    assert!(!root.join(INTENT).exists() && !root.join(".pending_restore").exists());
}

#[test]
#[ignore = "Hosted Windows only with isolated ACLs, replacement and competing metadata"]
fn native_cleaned_copies_deny_replacement_new_staging_shared_companions_and_writable_history() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in [
        "replace",
        "intent",
        "staged",
        "writable",
        "companion",
        "link",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (_, [a, b, c], _) = completed(root);
        let file = root.join(PRIOR).join(MAIN);
        let bytes = fs::read(&file).unwrap();
        match issue {
            "replace" => {
                fs::rename(&file, temp.path().join("old")).unwrap();
                write(&root.join(PRIOR), MAIN, &bytes);
            }
            "intent" => write(root, INTENT, b"{}"),
            "staged" => fs::create_dir(root.join(".pending_restore")).unwrap(),
            "writable" => share(&file, "*S-1-1-0:M"),
            "companion" => share(&root.join(PRIOR).join(OTHER), "*S-1-1-0:R"),
            "link" => fs::hard_link(&file, temp.path().join("alias")).unwrap(),
            _ => unreachable!(),
        }
        assert!(review(root, a, b, c, None, |_, _| panic!("unsupported change")).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
}
