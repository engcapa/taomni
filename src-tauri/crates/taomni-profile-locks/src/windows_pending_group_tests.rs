//! Exercise the new selection on two read-shared NTFS files with equal
//! contents. Neither the old scopes nor a decision for one peer can cover
//! the other. All calls require the original independent records.
use super::*;
use Primary::{Agent, Sessions};
use remaining::{GroupReview, Primary, review_group};

fn inspect(root: &Path, pair: Pair, target: Primary) -> (GroupReview, Vec<u8>) {
    let mut preview = None;
    let result = review_group(root, pair.0, pair.1, None, target, None, |view, bytes| {
        assert_eq!(view.member, target);
        assert_eq!(view.cleared, 0);
        assert_eq!(view.row.id, ID);
        assert_eq!(view.row.staged_files, 2);
        assert_eq!(view.row.numbered_files, 3);
        assert_eq!(view.row.previous_files, 1);
        assert_eq!(view.row.bytes, 6);
        assert_eq!(view.members.len(), 2);
        assert_eq!(view.members[0].primary, Agent);
        assert_eq!(view.members[1].primary, Sessions);
        assert!(view.members.iter().all(|item| item.bytes == 6));
        preview = Some((view.clone(), bytes.to_vec()));
        false
    })
    .unwrap();
    assert!(result.is_none());
    preview.unwrap()
}

fn begin(root: &Path) -> (PathBuf, Pair) {
    let (saved, pair) = start(root);
    for name in [MAIN, OTHER] {
        share(&root.join(STAGE).join(name), "*S-1-1-0:R");
    }
    refuse_remaining(root, pair);
    assert!(
        remaining::review_companion(
            root,
            pair.0,
            pair.1,
            remaining::Companion::Sessions,
            None,
            |_, _| panic!("peer shared")
        )
        .is_err()
    );
    (saved, pair)
}

fn apply(root: &Path, pair: Pair, view: &GroupReview, key: &[u8]) -> Option<GroupReview> {
    review_group(
        root,
        pair.0,
        pair.1,
        None,
        view.member,
        Some(view),
        |_, raw| raw == key,
    )
    .unwrap()
}

#[test]
#[ignore = "Hosted Windows only. Real exclusive peer handles, refreshed DACL and independent group selections"]
fn native_pending_group_rechecks_all_original_roles_after_every_single_decision() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, pair) = begin(root);
    let dir = root.join(STAGE);
    let files = [
        dir.join(MAIN),
        dir.join(OTHER),
        root.join(MAIN),
        root.join(OTHER),
        root.join(STATE),
        root.join(CONTROL),
        root.join(PRIOR).join(MAIN),
        saved.join("4"),
        saved.join("previous-agent").join(MAIN),
    ];
    let snapshot = || files.each_ref().map(|path| hash(&fs::read(path).unwrap()));
    let before = snapshot();
    let (a, first) = inspect(root, pair, Agent);
    let (b, second) = inspect(root, pair, Sessions);
    assert_ne!(first, second);
    assert!(a.row.change && b.row.change);
    assert_eq!(a.members, b.members);
    assert!(a.members.iter().all(|item| item.shared_read));
    assert!(apply(root, pair, &a, &second).is_none());
    assert!(apply(root, pair, &b, &first).is_none());
    assert!(review_group(root, pair.0, pair.1, None, Agent, None, |_, _| true).is_err());
    for issue in 0..8 {
        let mut stale = a.clone();
        match issue {
            0 => stale.members[1].bytes += 1,
            1 => stale.members[1].shared_read = false,
            2 => stale.members.swap(0, 1),
            3 => stale.cleared = 1,
            4 => stale.row.previous_files = 0,
            5 => stale.row.id = EPOCH.into(),
            6 => stale.row.change = false,
            _ => stale.members.truncate(1),
        }
        assert!(
            review_group(
                root,
                pair.0,
                pair.1,
                None,
                Agent,
                Some(&stale),
                |_, _| panic!("stale choice")
            )
            .unwrap()
            .is_none()
        );
    }
    // A peer ACL change can leave all human-readable fields identical.
    share(&files[1], "*S-1-5-32-545:R");
    assert!(apply(root, pair, &a, &first).is_none());
    assert_eq!(inspect(root, pair, Agent).0, a);
    assert!(files[..2].iter().all(|p| read_private(p, 64).is_err()));
    let (_, fresh) = inspect(root, pair, Agent);
    let (_, peer) = inspect(root, pair, Sessions);
    assert_ne!(fresh, first);
    let applied = apply(root, pair, &a, &fresh).unwrap();
    assert_eq!(inspect(root, pair, Agent).0, applied);
    assert!(!applied.row.change);
    assert!(!applied.members[0].shared_read);
    assert!(applied.members[1].shared_read);
    assert!(apply(root, pair, &a, &fresh).is_none());
    assert!(apply(root, pair, &b, &peer).is_none());
    assert_eq!(read_private(&files[0], 64).unwrap(), b"staged");
    assert!(read_private(&files[1], 64).is_err());
    let (remaining, last) = inspect(root, pair, Sessions);
    assert_eq!(remaining.members, applied.members);
    assert!(apply(root, pair, &remaining, &peer).is_none());
    let done = apply(root, pair, &remaining, &last).unwrap();
    assert!(!done.row.change);
    assert!(done.members.iter().all(|m| !m.shared_read));
    assert_eq!(read_private(&files[1], 64).unwrap(), b"staged");
    assert!(!inspect_pending(root, pair).0.change);
    assert_eq!(snapshot(), before);
    assert!(!root.join(INTENT).exists());
}

#[test]
#[ignore = "Hosted Windows only. A malformed, busy or writable peer blocks even the other selected member"]
fn native_pending_group_cannot_reinterpret_missing_or_untrusted_peers_as_read_only() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in 0..14 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, mut pair) = begin(root);
        let (old, proof) = inspect(root, pair, Agent);
        let dir = root.join(STAGE);
        let peer = dir.join(OTHER);
        let mut held = None;
        let mut tail = None;
        match issue {
            0 => share(&peer, "*S-1-1-0:M"),
            1 => {
                fs::rename(&peer, temp.path().join("preserved")).unwrap();
                write(&dir, OTHER, b"staged");
                share(&peer, "*S-1-1-0:R");
            }
            2 => fs::write(&peer, b"edited").unwrap(),
            3 => held = Some(fs::File::open(&peer).unwrap()),
            4 => fs::remove_file(&peer).unwrap(),
            5 => write(&dir, "notes.db", b"staged"),
            6 => write(&dir, "taomni.db-wal", b"wal"),
            7 => write(root, INTENT, b"{}"),
            8 => fs::hard_link(&peer, temp.path().join("alias")).unwrap(),
            9 => share(&saved.join("4"), "*S-1-1-0:R"),
            10 => share(&root.join(OTHER), "*S-1-1-0:R"),
            11 => pair.1 = [3; 32],
            12 => tail = Some([4; 32]),
            _ => pair = (pair.1, pair.0),
        }
        assert!(
            review_group(root, pair.0, pair.1, tail, Agent, None, |_, _| panic!(
                "unsafe"
            ))
            .is_err(),
            "{issue}"
        );
        assert!(
            review_group(root, pair.0, pair.1, tail, Agent, Some(&old), |_, now| now
                == proof.as_slice())
            .is_err(),
            "{issue}"
        );
        drop(held);
        assert!(read_private(&dir.join(MAIN), 64).is_err());
        assert!(root.join(CONTROL).exists());
        assert_eq!(root.join(INTENT).exists(), issue == 7);
    }
}
