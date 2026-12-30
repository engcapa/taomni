//! A pending staging directory can block both direct and closed recovery.
//! Every transition is restricted to one original numbered Agent member.
use super::*;
use remaining::{OrdinalReview, Primary, review_pending_ordinals as review};

fn begin(root: &Path) -> (PathBuf, Pair) {
    let (saved, pair) = start(root);
    for file in [
        saved.join("0"),
        saved.join("3"),
        root.join(STAGE).join(MAIN),
        root.join(STAGE).join(OTHER),
    ] {
        share(&file, "*S-1-1-0:R");
    }
    refuse_remaining(root, pair);
    assert!(
        remaining::review_group(
            root,
            pair.0,
            pair.1,
            None,
            Primary::Agent,
            None,
            |_, _| panic!("ordinal unresolved")
        )
        .is_err()
    );
    assert!(
        review_closed_agent_member(root, pair.0, None, |_, _, _, _| panic!("stage present"))
            .is_err()
    );
    (saved, pair)
}

fn inspect(root: &Path, pair: Pair) -> (OrdinalReview, Vec<u8>) {
    let mut preview = None;
    assert!(
        review(root, pair.0, pair.1, 0, None, None, |view, bytes| {
            assert_eq!(view.numbered.id, ID);
            assert_eq!(view.numbered.guarded_files, 1);
            assert_eq!(
                view.numbered
                    .members
                    .iter()
                    .map(|row| (row.ordinal, row.name, row.bytes))
                    .collect::<Vec<_>>(),
                [(0, MAIN, 7), (3, WAL, 7)]
            );
            assert_eq!(view.remaining.len(), 2);
            assert_eq!(view.remaining[0].primary, Primary::Agent);
            assert_eq!(view.remaining[1].primary, Primary::Sessions);
            assert!(view.remaining.iter().all(|r| r.shared_read && r.bytes == 6));
            assert_eq!(view.cleared, 0);
            assert_eq!(view.previous_files, 1);
            preview = Some((view.clone(), bytes.to_owned()));
            false
        })
        .unwrap()
        .is_none()
    );
    preview.unwrap()
}

#[test]
#[ignore = "Hosted Windows only. Independent ordinal and group approvals with real DACL and NTFS metadata"]
fn native_pending_ordinal_releases_one_original_before_any_staged_transition() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, pair) = begin(root);
    let files = [
        saved.join("0"),
        saved.join("3"),
        root.join(STAGE).join(MAIN),
        root.join(STAGE).join(OTHER),
        root.join(CONTROL),
        root.join(STATE),
        root.join(MAIN),
        root.join(OTHER),
        saved.join("4"),
        saved.join("previous-agent").join(MAIN),
        root.join(PRIOR).join(MAIN),
    ];
    let snapshot = || files.each_ref().map(|path| hash(&fs::read(path).unwrap()));
    let before = snapshot();
    let (first, key) = inspect(root, pair);
    let a = &first.numbered.members[0];
    let b = &first.numbered.members[1];
    assert_eq!(first.numbered.remaining(), 2);
    assert!(review(root, pair.0, pair.1, 0, None, None, |_, _| true).is_err());
    for issue in 0..4 {
        let mut stale = a.clone();
        match issue {
            0 => stale.change = false,
            1 => stale.ordinal = 4,
            2 => stale.name = OTHER,
            _ => stale.bytes += 1,
        }
        assert!(
            review(root, pair.0, pair.1, 0, None, Some(&stale), |_, _| panic!(
                "stale selection"
            ))
            .unwrap()
            .is_none()
        );
    }
    let apply = |member, proof: &[u8]| {
        review(root, pair.0, pair.1, 0, None, Some(member), |_, raw| {
            raw == proof
        })
        .unwrap()
    };
    share(&files[3], "*S-1-5-32-545:R");
    assert!(apply(a, &key).is_none());
    assert!(
        files[..4]
            .iter()
            .all(|path| read_private(path, 64).is_err())
    );
    let (same, fresh) = inspect(root, pair);
    assert_eq!(same, first);
    assert_ne!(fresh, key);
    let after = apply(a, &fresh).unwrap();
    assert_eq!(after.numbered.remaining(), 1);
    assert_eq!(after, inspect(root, pair).0);
    assert!(apply(a, &fresh).is_none());
    assert!(apply(b, &fresh).is_none());
    assert_eq!(read_private(&files[0], 64).unwrap(), b"primary");
    assert!(
        files[1..4]
            .iter()
            .all(|path| read_private(path, 64).is_err())
    );
    assert!(
        remaining::review_group(
            root,
            pair.0,
            pair.1,
            None,
            Primary::Agent,
            None,
            |_, _| panic!()
        )
        .is_err()
    );
    let done = apply(b, &inspect(root, pair).1).unwrap();
    assert_eq!(done.numbered.remaining(), 0);
    assert_eq!(done, inspect(root, pair).0);
    assert_eq!(read_private(&files[1], 64).unwrap(), b"pending");
    assert!(
        files[2..4]
            .iter()
            .all(|path| read_private(path, 64).is_err())
    );
    let mut next = false;
    remaining::review_group(
        root,
        pair.0,
        pair.1,
        None,
        Primary::Agent,
        None,
        |view, raw| {
            next = true;
            assert_ne!(raw, key);
            assert!(view.row.change);
            assert_eq!(view.members, done.remaining);
            false
        },
    )
    .unwrap();
    assert!(next);
    assert_eq!(snapshot(), before);
    assert!(!root.join(INTENT).exists());
}

#[test]
#[ignore = "Hosted Windows only. Stage and original member replacements or unsafe peers block all decisions"]
fn native_pending_ordinal_requires_both_object_sets_and_the_exact_independent_records() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in 0..17 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, mut pair) = begin(root);
        let (first, key) = inspect(root, pair);
        let dir = root.join(STAGE);
        let selected = saved.join("0");
        let peer = dir.join(OTHER);
        let mut held = None;
        let mut tail = None;
        let mut cleared = 0;
        match issue {
            0 | 1 => {
                let path = if issue == 0 { &peer } else { &selected };
                let data = fs::read(path).unwrap();
                fs::rename(path, temp.path().join("preserve")).unwrap();
                write(
                    path.parent().unwrap(),
                    path.file_name().unwrap().to_str().unwrap(),
                    &data,
                );
                share(path, "*S-1-1-0:R");
            }
            2 => share(&peer, "*S-1-1-0:M"),
            3 => held = Some(fs::File::open(&peer).unwrap()),
            4 => fs::write(&peer, b"edited").unwrap(),
            5 => fs::remove_file(&peer).unwrap(),
            6 => fs::hard_link(&peer, temp.path().join("peer")).unwrap(),
            7 => share(&saved.join("3"), "*S-1-1-0:M"),
            8 => share(&saved.join("4"), "*S-1-1-0:R"),
            9 => share(&root.join(MAIN), "*S-1-1-0:R"),
            10 => write(root, INTENT, b"{}"),
            11 => pair.0 = [3; 32],
            12 => pair.1 = [4; 32],
            13 => tail = Some([4; 32]),
            14 => cleared = 1,
            15 => {
                cleared = 1;
                fs::remove_file(&peer).unwrap();
                tail = Some([7; 32]);
            }
            _ => write(&dir, "notes.db", b"extra"),
        }
        assert!(
            review(root, pair.0, pair.1, cleared, tail, None, |_, _| panic!(
                "unsafe preview"
            ))
            .is_err(),
            "{issue}"
        );
        assert!(
            review(
                root,
                pair.0,
                pair.1,
                cleared,
                tail,
                Some(&first.numbered.members[0]),
                |_, raw| raw == key
            )
            .is_err(),
            "{issue}"
        );
        drop(held);
        assert!(read_private(&selected, 64).is_err());
        assert!(root.join(CONTROL).exists());
        assert_eq!(root.join(INTENT).exists(), issue == 10);
    }
}
