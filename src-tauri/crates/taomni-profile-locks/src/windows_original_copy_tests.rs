//! Hosted only. No ordinary restore, repair or permission widening in production.
use super::*;
use crate::windows_private_files::pending_agent_restore::{
    BeforeRotation, CopiesReview, CopyFamily, CopyMember, OriginalPosition, review_original_copies,
};

pub(super) fn setup(root: &Path, phase: BeforeRotation) -> PathBuf {
    let saved = match phase {
        BeforeRotation::Committed => prepare(root),
        BeforeRotation::Unchanged => replaced::fixture(root),
        BeforeRotation::Replacing => {
            let saved = replaced::fixture(root);
            write_private_atomic(&root.join(MAIN), b"staged", true).unwrap();
            saved
        }
    };
    let rolling = root.join(PRIOR);
    fs::remove_file(rolling.join(MAIN)).unwrap();
    broad(&rolling, MAIN, "(A;;GR;;;WD)", b"before");
    broad(&rolling, WAL, "(A;;GR;;;WD)", b"old-log");
    let control = root.join(CONTROL);
    let mut record: serde_json::Value =
        serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    record["agent_copies"]["previous"][1] = json!(hash(b"old-log"));
    write_private_atomic(&control, record.to_string().as_bytes(), true).unwrap();
    saved
}

fn preview(root: &Path, phase: BeforeRotation) -> (CopiesReview, OriginalPosition, Vec<u8>) {
    let mut seen = None;
    let result = review_original_copies(root, phase, None, |view, position, proof| {
        seen = Some((view.clone(), position.clone(), proof.to_vec()));
        false
    })
    .unwrap();
    assert!(result.is_none());
    seen.unwrap()
}

fn denied(root: &Path, phase: BeforeRotation) {
    assert!(
        review_original_copies(root, phase, None, |_, _, _| panic!("invalid evidence")).is_err()
    );
}

fn apply(
    root: &Path,
    phase: BeforeRotation,
    target: &CopyMember,
    token: &[u8],
) -> Option<CopiesReview> {
    review_original_copies(root, phase, Some(target), |_, _, proof| proof == token)
        .unwrap()
        .map(|(view, _)| view)
}

const PHASES: [BeforeRotation; 3] = [
    BeforeRotation::Unchanged,
    BeforeRotation::Replacing,
    BeforeRotation::Committed,
];

#[test]
#[ignore = "Hosted Windows NTFS only. Recheck active and saved files on both sides of a single DACL change"]
fn native_original_copies_protect_only_one_old_member_in_each_verified_initial_state() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for phase in PHASES {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("owner");
        let saved = setup(root, phase);
        let retain = || {
            [
                saved.join("0"),
                saved.join("3"),
                saved.join("4"),
                root.join(MAIN),
                root.join(OTHER),
                root.join(INTENT),
                root.join(CONTROL),
                root.join(PRIOR).join(MAIN),
                root.join(PRIOR).join(WAL),
                root.join(".pending_restore/databases").join(MAIN),
            ]
            .map(|p| fs::read(p).unwrap())
        };
        let old = retain();
        for other in PHASES {
            if phase != other {
                denied(root, other);
            }
        }
        let (view, position, token) = preview(root, phase);
        assert_eq!(position.phase, phase);
        assert_eq!(position.staged_files, 2);
        assert_eq!(
            position.previous_directory,
            phase == BeforeRotation::Committed
        );
        assert_eq!(
            position.replacement.is_some(),
            phase == BeforeRotation::Replacing
        );
        assert_eq!(view.numbered.remaining(), 2);
        assert_eq!(view.copies.len(), 2);
        assert!(
            view.copies
                .iter()
                .all(|row| row.family == CopyFamily::Rolling && row.shared_read)
        );
        let [primary, log] = view.copies[..] else {
            unreachable!()
        };
        assert_eq!((primary.name, log.name), (MAIN, WAL));
        let other = CopyMember {
            family: CopyFamily::Previous,
            ..log
        };
        assert!(review_original_copies(root, phase, Some(&other), |_, _, _| panic!()).is_err());
        assert!(apply(root, phase, &log, b"obsolete").is_none());
        let post = apply(root, phase, &log, &token).unwrap();
        assert!(post.copies[0].shared_read);
        assert!(!post.copies[1].shared_read);
        assert_eq!(post.numbered, view.numbered);
        assert!(apply(root, phase, &primary, &token).is_none());
        assert_eq!(retain(), old);
        let (fresh, state, next) = preview(root, phase);
        assert_eq!((fresh, state), (post, position));
        assert_ne!(token, next);
        let done = apply(root, phase, &primary, &next).unwrap();
        assert!(done.copies.iter().all(|row| !row.shared_read));
        assert_eq!(done.numbered, view.numbered);
        assert_eq!(retain(), old);
        assert_eq!(
            read_private(&root.join(PRIOR).join(MAIN), 64).unwrap(),
            b"before"
        );
        assert_eq!(
            read_private(&root.join(PRIOR).join(WAL), 64).unwrap(),
            b"old-log"
        );
    }
}

#[test]
#[ignore = "Hosted Windows NTFS only. Preserve every original and reject stale or incomplete evidence"]
fn native_original_copies_refuse_changed_phase_shared_write_busy_files_and_incomplete_families() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in 0..10 {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("owner");
        let phase = BeforeRotation::Unchanged;
        let saved = setup(root, phase);
        let (_, _, token) = preview(root, phase);
        let rolling = root.join(PRIOR);
        let before = &rolling.join(MAIN);
        match issue {
            0 => fs::remove_file(root.join(INTENT)).unwrap(),
            1 => fs::remove_file(saved.join("0")).unwrap(),
            2 => fs::remove_file(rolling.join(WAL)).unwrap(),
            3 => write(&rolling, "extra.db", b"unknown"),
            4 => create_sqlite_directory(&saved.join("previous-agent")).unwrap(),
            5 => write_private_atomic(&root.join(MAIN), b"staged", true).unwrap(),
            6 => {
                let held = fs::File::open(before).unwrap();
                denied(root, phase);
                drop(held);
                assert!(preview(root, phase).0.copies[0].shared_read);
                continue;
            }
            7 | 8 | 9 => {
                fs::remove_file(rolling.join(WAL)).unwrap();
                let access = if issue == 7 {
                    "(A;;GW;;;WD)"
                } else {
                    "(A;;GR;;;WD)"
                };
                let bytes: &[u8] = if issue == 8 { b"changed" } else { b"old-log" };
                broad(&rolling, WAL, access, bytes);
                if issue == 9 {
                    let review = preview(root, phase).0;
                    assert!(apply(root, phase, &review.copies[0], &token).is_none());
                    assert!(preview(root, phase).0.copies[0].shared_read);
                    continue;
                }
            }
            _ => unreachable!(),
        }
        denied(root, phase);
        assert_eq!(fs::read(before).unwrap(), b"before");
    }
}
