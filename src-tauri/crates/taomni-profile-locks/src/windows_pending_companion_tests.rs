//! Exercise the independent scope with real handles and an identical pair
//! of staged byte sequences. Older decisions cannot change a companion.
use super::*;
use crate::windows_private_files::pending_agent_restore::{
    Companion, CompanionReview, review_companion,
};

fn current(root: &Path, pair: Pair) -> (CompanionReview, Vec<u8>) {
    let mut preview = None;
    let result = review_companion(
        root,
        pair.0,
        pair.1,
        Companion::Sessions,
        None,
        |row, proof| {
            assert_eq!(row.companion.name(), OTHER);
            assert_eq!(row.row.id, ID);
            assert_eq!(row.row.bytes, 6);
            assert_eq!(row.row.staged_files, 2);
            assert_eq!(row.row.numbered_files, 3);
            assert_eq!(row.row.previous_files, 1);
            preview = Some((row.clone(), proof.to_vec()));
            false
        },
    )
    .unwrap();
    assert_eq!(result, None);
    preview.unwrap()
}

fn rejected(root: &Path, pair: Pair) {
    for role in [Companion::Notes, Companion::Sessions] {
        assert!(
            review_companion(root, pair.0, pair.1, role, None, |_, _| panic!("invalid")).is_err()
        );
    }
}

#[test]
#[ignore = "Hosted Windows. Verify exact original NTFS identity, independent decisions and post-ACL readback"]
fn native_pending_companion_narrows_only_the_exact_staged_session_member() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, pair) = start(root);
    let target = root.join(STAGE).join(OTHER);
    let agent = root.join(STAGE).join(MAIN);
    let (private, proof) = current(root, pair);
    assert!(!private.row.change);
    let (old, evidence) = inspect_pending(root, pair);
    assert_eq!(old, private.row);
    assert_ne!(proof, evidence);
    assert!(
        review_companion(
            root,
            pair.0,
            pair.1,
            Companion::Notes,
            None,
            |_, _| panic!()
        )
        .is_err()
    );
    let files = [
        target.clone(),
        agent.clone(),
        root.join(OTHER),
        root.join(MAIN),
        saved.join("4"),
        root.join(PRIOR).join(OTHER),
        saved.join("previous-agent").join(MAIN),
        root.join(STATE),
        root.join(CONTROL),
    ];
    let snapshot = || files.each_ref().map(|p| hash(&fs::read(p).unwrap()));
    let original = snapshot();
    share(&target, "*S-1-1-0:R");
    assert!(read_private(&target, 64).is_err());
    refuse_remaining(root, pair);
    let (choice, decision) = current(root, pair);
    assert!(choice.row.change);
    assert_eq!(choice.row.bytes, old.bytes);
    assert!(
        review_companion(root, pair.0, pair.1, Companion::Sessions, None, |_, _| true).is_err()
    );
    let decline = |row: &CompanionReview| {
        review_companion(
            root,
            pair.0,
            pair.1,
            Companion::Sessions,
            Some(row),
            |_, _| panic!("stale"),
        )
        .unwrap()
    };
    for change in 0..7 {
        let mut stale = choice.clone();
        match change {
            0 => stale.companion = Companion::Notes,
            1 => stale.row.bytes += 1,
            2 => stale.row.staged_files = 3,
            3 => stale.row.previous_files = 2,
            4 => stale.row.numbered_files += 1,
            5 => stale.row.change = false,
            _ => stale.row.id = EPOCH.into(),
        }
        assert!(decline(&stale).is_none());
    }
    assert!(
        review_companion(
            root,
            pair.0,
            pair.1,
            Companion::Sessions,
            Some(&choice),
            |_, _| false
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(snapshot(), original);
    let held = fs::File::open(&target).unwrap();
    rejected(root, pair);
    drop(held);
    share(&target, "*S-1-5-32-545:R");
    assert!(
        review_companion(
            root,
            pair.0,
            pair.1,
            Companion::Sessions,
            Some(&choice),
            |_, now| now == decision.as_slice()
        )
        .unwrap()
        .is_none()
    );
    let (again, fresh) = current(root, pair);
    assert_ne!(fresh, decision);
    assert_eq!(again, choice);
    let applied = review_companion(
        root,
        pair.0,
        pair.1,
        Companion::Sessions,
        Some(&again),
        |item, now| item == &choice && now == fresh.as_slice(),
    )
    .unwrap()
    .unwrap();
    assert!(!applied.row.change);
    assert_eq!(applied.companion, Companion::Sessions);
    assert_eq!(current(root, pair).0, applied);
    assert!(decline(&again).is_none());
    assert_eq!(snapshot(), original);
    assert_eq!(read_private(&target, 64).unwrap(), b"staged");
    assert_eq!(read_private(&agent, 64).unwrap(), b"staged");
    assert!(!inspect_pending(root, pair).0.change);
    assert!(!root.join(INTENT).exists());
}

#[test]
#[ignore = "Hosted Windows only with controlled evidence failure, private copies and non-target ACL checks"]
fn native_pending_companion_never_trusts_replacements_extra_roles_or_writable_history() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in 0..18 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, pair) = start(root);
        let dir = root.join(STAGE);
        let target = dir.join(OTHER);
        share(&target, "*S-1-1-0:R");
        let (choice, token) = current(root, pair);
        let replace = |file: PathBuf| {
            let bytes = fs::read(&file).unwrap();
            fs::rename(&file, temp.path().join("preserved")).unwrap();
            write_private_atomic(&file, &bytes, false).unwrap();
        };
        let mut witness = pair;
        match issue {
            0 => share(&target, "*S-1-1-0:M"),
            1 => {
                replace(target.clone());
                share(&target, "*S-1-1-0:R");
            }
            2 => share(&dir.join(MAIN), "*S-1-1-0:R"),
            3 => replace(dir.join(MAIN)),
            4 => replace(root.join(OTHER)),
            5 => replace(saved.join("4")),
            6 => replace(root.join(PRIOR).join(OTHER)),
            7 => replace(root.join(CONTROL)),
            8 => replace(root.join(STATE)),
            9 => write(root, INTENT, b"{}"),
            10 => fs::remove_file(dir.join(MAIN)).unwrap(),
            11 => write(&dir, "notes.db", b"staged"),
            12 => write(&dir, "taomni.db-journal", b"sidecar"),
            13 => fs::hard_link(&target, temp.path().join("other-name")).unwrap(),
            14 => write(root, "taomni.db-wal", b"sidecar"),
            15 => witness = (pair.1, pair.0),
            16 => witness.1 = [42; 32],
            _ => fs::write(&target, b"edited").unwrap(),
        };
        rejected(root, witness);
        assert!(
            review_companion(
                root,
                witness.0,
                witness.1,
                Companion::Sessions,
                Some(&choice),
                |_, current| current == token.as_slice()
            )
            .is_err()
        );
        assert!(read_private(&target, 64).is_err(), "{issue}");
        assert!(root.join(CONTROL).exists());
        assert_eq!(root.join(INTENT).exists(), issue == 9);
    }
}
