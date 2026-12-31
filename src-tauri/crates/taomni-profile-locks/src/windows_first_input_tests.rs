use super::*;
use crate::windows_private_files::pending_agent_restore::{RollbackInputs, review_first_inputs};

fn empty(root: &Path, phase: InputPhase) -> PathBuf {
    // Construct the disposable fixture before starting any approvals.
    let saved = setup(root, phase);
    for name in [MAIN, WAL] {
        fs::remove_file(root.join(PRIOR).join(name)).unwrap();
    }
    let path = root.join(CONTROL);
    let mut document: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["agent_copies"]["previous"] = serde_json::json!([null, null, null, null]);
    write_private_atomic(&path, document.to_string().as_bytes(), true).unwrap();
    saved
}

fn inspect_first(root: &Path, phase: InputPhase) -> (InputReview, Vec<u8>) {
    let mut result = None;
    assert!(
        review_first_inputs(root, phase, None, |view, proof| {
            result = Some((view.clone(), proof.to_vec()));
            false
        })
        .unwrap()
        .is_none()
    );
    result.unwrap()
}

fn deny_first(root: &Path, phase: InputPhase) {
    assert!(review_first_inputs(root, phase, None, |_, _| panic!("wrong original")).is_err());
}

#[test]
#[ignore = "Hosted NTFS: explicit first input scope and held rollback handles"]
fn native_first_inputs_bind_each_active_or_staged_file_without_creating_a_rolling_member() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for phase in [InputPhase::Unchanged, InputPhase::Replacing] {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("owner");
        let saved = empty(root, phase);
        denied(root, phase);
        let digest = || {
            [
                root.join(MAIN),
                root.join(WAL),
                root.join(STAGED).join(MAIN),
                root.join(CONTROL),
                root.join(INTENT),
                saved.join("0"),
                saved.join("3"),
                saved.join("4"),
            ]
            .map(|p| hash(&fs::read(p).unwrap()))
        };
        let original = digest();
        let (initial, old) = inspect_first(root, phase);
        assert!(initial.rolling.is_empty());
        assert_eq!(initial.inputs.len(), 3);
        assert!(RollbackInputs::pin(root, [None; 4]).is_err());
        for index in [2, 1, 0] {
            let (current, token) = inspect_first(root, phase);
            if index != 2 {
                assert_ne!(token, old);
                assert!(
                    review_first_inputs(
                        root,
                        phase,
                        Some(&current.inputs[index]),
                        |_, proof| proof == old.as_slice()
                    )
                    .unwrap()
                    .is_none()
                );
            }
            let mut expected = current.clone();
            expected.inputs[index].shared_read = false;
            let after =
                review_first_inputs(root, phase, Some(&current.inputs[index]), |_, proof| {
                    proof == token.as_slice()
                })
                .unwrap()
                .unwrap();
            assert_eq!(after, expected);
            assert_eq!(digest(), original);
            assert!(fs::read_dir(root.join(PRIOR)).unwrap().next().is_none());
        }
        let guard = RollbackInputs::pin(root, [None; 4]).unwrap();
        assert!(guard.had_staging());
        guard.verify().unwrap();
        assert!(fs::File::open(root.join(STAGED).join(MAIN)).is_err());
        // A previously absent role becomes occupied after a valid pin.
        write_private_atomic(&root.join(PRIOR).join(WAL), b"new", false).unwrap();
        assert!(guard.verify().is_err());
        drop(guard);
        deny_first(root, phase);
        assert_eq!(digest(), original);
    }
}

#[test]
#[ignore = "Hosted NTFS: reject later loss, subsequent creation, writer, occupied sidecar and stale consent"]
fn native_first_inputs_never_reconstruct_original_absence_from_a_modified_live_directory() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for case in 0..8 {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("owner");
        let phase = InputPhase::Unchanged;
        let rolling = root.join(PRIOR);
        let stage = root.join(STAGED);
        if case == 0 {
            setup(root, phase);
            fs::remove_file(rolling.join(MAIN)).unwrap();
            fs::remove_file(rolling.join(WAL)).unwrap();
        } else {
            empty(root, phase);
            let (first, ticket) = inspect_first(root, phase);
            match case {
                1 => fs::remove_dir(&rolling).unwrap(),
                2 => write_private_atomic(&rolling.join(MAIN), b"added", false).unwrap(),
                3 => write_private_atomic(&rolling.join(WAL), b"unexpected", false).unwrap(),
                4 => replace(&stage, MAIN, b"staged", WRITE_GRANT),
                5 => fs::remove_file(root.join(INTENT)).unwrap(),
                6 => replace(root, WAL, b"changed", READ_GRANT),
                _ => {
                    replace(&stage, MAIN, b"staged", READ_GRANT);
                    assert_ne!(inspect_first(root, phase).1, ticket);
                    assert!(
                        review_first_inputs(root, phase, Some(&first.inputs[0]), |_, proof| proof
                            == ticket.as_slice())
                        .unwrap()
                        .is_none()
                    );
                    assert_eq!(inspect_first(root, phase).0, first);
                    continue;
                }
            }
        }
        deny_first(root, phase);
        denied(root, phase);
    }
}
