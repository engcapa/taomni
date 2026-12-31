//! Real NTFS handles and DACLs. Never run against a user profile.
use super::*;
#[path = "windows_first_input_tests.rs"]
mod first;
use crate::windows_private_files::pending_agent_restore::{
    BeforeRotation, InputMember, InputPhase, InputReview, InputSource, review_original_copies,
    review_uncommitted_inputs,
};

fn original(phase: InputPhase) -> BeforeRotation {
    match phase {
        InputPhase::Unchanged => BeforeRotation::Unchanged,
        InputPhase::Replacing => BeforeRotation::Replacing,
    }
}

fn replace(folder: &Path, name: &str, bytes: &[u8], grant: &str) {
    fs::remove_file(folder.join(name)).unwrap();
    broad(folder, name, grant, bytes);
}

const READ_GRANT: &str = "(A;;GR;;;WD)";
const WRITE_GRANT: &str = "(A;;GW;;;WD)";
const STAGED: &str = ".pending_restore/databases";

fn setup(root: &Path, phase: InputPhase) -> PathBuf {
    let saved = original_copy::setup(root, original(phase));
    let bytes: &[u8] = if phase == InputPhase::Replacing {
        b"staged"
    } else {
        b"primary"
    };
    replace(root, MAIN, bytes, READ_GRANT);
    replace(root, WAL, b"pending", READ_GRANT);
    replace(&root.join(STAGED), MAIN, b"staged", READ_GRANT);
    saved
}

fn inspect(root: &Path, phase: InputPhase) -> (InputReview, Vec<u8>) {
    let mut seen = None;
    assert!(
        review_uncommitted_inputs(root, phase, None, |view, proof| {
            seen = Some((view.clone(), proof.to_vec()));
            false
        })
        .unwrap()
        .is_none()
    );
    seen.unwrap()
}

fn denied(root: &Path, phase: InputPhase) {
    assert!(
        review_uncommitted_inputs(root, phase, None, |_, _| panic!("invalid snapshot")).is_err()
    );
}

fn apply(
    root: &Path,
    phase: InputPhase,
    member: InputMember,
    ticket: &[u8],
) -> Option<InputReview> {
    review_uncommitted_inputs(root, phase, Some(&member), |_, proof| proof == ticket).unwrap()
}

#[test]
#[ignore = "Hosted Windows only. Active and staged shared readings before a restore commit"]
fn native_uncommitted_inputs_narrow_one_verified_location_then_require_fresh_rolling_consent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for phase in [InputPhase::Unchanged, InputPhase::Replacing] {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("owner");
        let saved = setup(root, phase);
        let bytes = || {
            [
                root.join(STATE),
                root.join(INTENT),
                root.join(CONTROL),
                root.join(OTHER),
                root.join(MAIN),
                root.join(WAL),
                root.join(PRIOR).join(MAIN),
                root.join(PRIOR).join(WAL),
                root.join(STAGED).join(MAIN),
                root.join(STAGED).join(OTHER),
                saved.join("0"),
                saved.join("3"),
                saved.join("4"),
            ]
            .map(|p| fs::read(p).unwrap())
        };
        let originals = bytes();
        let (view, first) = inspect(root, phase);
        assert_eq!(view.staged_files, 2);
        assert_eq!(view.numbered.remaining(), 2);
        assert_eq!(view.rolling.len(), 2);
        assert!(view.rolling.iter().all(|r| r.shared_read));
        assert!(view.inputs.iter().all(|r| r.shared_read));
        assert_eq!(view.replacement.is_some(), phase == InputPhase::Replacing);
        let [live, wal, staged] = view.inputs[..] else {
            panic!()
        };
        assert_eq!((live.source, live.name), (InputSource::Active, MAIN));
        assert_eq!((wal.source, wal.name), (InputSource::Active, WAL));
        assert_eq!((staged.source, staged.name), (InputSource::Staged, MAIN));
        assert!(apply(root, phase, staged, b"not confirmed").is_none());
        for fake in [
            InputMember {
                name: WAL,
                ..staged
            },
            InputMember {
                name: OTHER,
                ..live
            },
            InputMember { bytes: 0, ..live },
            InputMember {
                shared_read: false,
                ..staged
            },
        ] {
            assert!(review_uncommitted_inputs(root, phase, Some(&fake), |_, _| panic!()).is_err());
        }
        let mut expected = view.clone();
        for (index, current) in [(2, staged), (0, live), (1, wal)] {
            assert!(
                review_original_copies(root, original(phase), None, |_, _, _| panic!()).is_err()
            );
            let (before, proof) = inspect(root, phase);
            assert_eq!(before, expected);
            if current != staged {
                assert_ne!(first, proof);
                assert!(apply(root, phase, current, &first).is_none());
            }
            let actual = apply(root, phase, current, &proof).unwrap();
            expected.inputs[index].shared_read = false;
            assert_eq!(actual, expected);
            assert_eq!(bytes(), originals);
            assert_eq!(inspect(root, phase).0, expected);
            assert!(
                review_uncommitted_inputs(root, phase, Some(&current), |_, _| panic!()).is_err()
            );
        }
        let mut seen = false;
        assert!(
            review_original_copies(root, original(phase), None, |copies, _, _| {
                seen = true;
                assert_eq!(copies.copies, view.rolling);
                assert_eq!(copies.numbered, view.numbered);
                false
            })
            .unwrap()
            .is_none()
        );
        assert!(seen);
        assert_eq!(bytes(), originals);
        assert!(!saved.join("previous-agent").exists());
    }
}

#[test]
#[ignore = "Hosted Windows only. No mixed payload, busy or unverifiable role may be adopted"]
fn native_uncommitted_inputs_deny_missing_records_changed_generation_and_writable_or_replaced_peers()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let phase = InputPhase::Unchanged;
    for issue in 0..17 {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("owner");
        let saved = setup(root, phase);
        let stage = &root.join(STAGED);
        let rolling = &root.join(PRIOR);
        let (view, ticket) = inspect(root, phase);
        let target = view.inputs[0];
        match issue {
            0 => fs::remove_file(root.join(INTENT)).unwrap(),
            1 => fs::remove_file(root.join(CONTROL)).unwrap(),
            2 => fs::remove_file(saved.join("0")).unwrap(),
            3 => fs::remove_file(stage.join(OTHER)).unwrap(),
            4 => replace(root, MAIN, b"primary", WRITE_GRANT),
            5 => replace(stage, MAIN, b"staged", WRITE_GRANT),
            6 => replace(rolling, WAL, b"old-log", WRITE_GRANT),
            7 => replace(&saved, "3", b"pending", WRITE_GRANT),
            8 => replace(stage, OTHER, b"second", READ_GRANT),
            9 => replace(root, OTHER, b"desktop", READ_GRANT),
            10 => replace(root, WAL, b"changed", READ_GRANT),
            11 => write(stage, "unexpected.db", b"extra"),
            12 => write_private_atomic(
                &root.join(STATE),
                json!({"formatVersion":1,"generation":ID})
                    .to_string()
                    .as_bytes(),
                true,
            )
            .unwrap(),
            13 => {
                let busy = fs::File::open(stage.join(MAIN)).unwrap();
                denied(root, phase);
                drop(busy);
                assert_eq!(inspect(root, phase).0, view);
                continue;
            }
            14..=16 => {
                match issue {
                    14 => replace(root, MAIN, b"primary", READ_GRANT),
                    15 => replace(stage, MAIN, b"staged", READ_GRANT),
                    _ => replace(rolling, MAIN, b"before", READ_GRANT),
                }
                assert!(apply(root, phase, target, &ticket).is_none());
                assert_eq!(inspect(root, phase).0, view);
                continue;
            }
            _ => unreachable!(),
        }
        denied(root, phase);
        assert_eq!(fs::read(root.join(MAIN)).unwrap(), b"primary");
    }
}

#[test]
#[ignore = "Hosted Windows only. Changed progress must be rediscovered before consent"]
fn native_uncommitted_inputs_bind_removed_slots_without_accepting_commit_or_a_later_family_first() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("owner");
    setup(root, InputPhase::Unchanged);
    denied(root, InputPhase::Replacing);
    write_private_atomic(&root.join(OTHER), b"second", true).unwrap();
    denied(root, InputPhase::Unchanged);
    denied(root, InputPhase::Replacing);
    replace(root, MAIN, b"staged", READ_GRANT);
    denied(root, InputPhase::Replacing);
    fs::remove_file(root.join(WAL)).unwrap();
    let (post, _) = inspect(root, InputPhase::Replacing);
    assert_eq!(post.inputs.len(), 2);
    assert_eq!(post.replacement.unwrap().removed, ["agent:wal"]);
    let mut control: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(CONTROL)).unwrap()).unwrap();
    control["committed"] = json!(true);
    write_private_atomic(&root.join(CONTROL), control.to_string().as_bytes(), true).unwrap();
    denied(root, InputPhase::Unchanged);
    denied(root, InputPhase::Replacing);
}
