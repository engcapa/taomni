use super::*;
use crate::committed_journal::{NOTES, Saved};
use std::collections::BTreeMap;

fn observed(bits: usize) -> [bool; 4] {
    [1, 2, 4, 8].map(|bit| bits & bit != 0)
}

fn plan(old: usize, new: usize) -> Plan {
    let mut numbered = BTreeMap::new();
    numbered.insert(
        0,
        Saved {
            name: NOTES[0],
            sha256: "f".repeat(64),
        },
    );
    // Original destination order. Ordinals 1 to 3 are absent notes siblings.
    for (index, n) in [0, 3, 2, 1].into_iter().enumerate() {
        if observed(new)[n] {
            numbered.insert(
                u32::try_from(index + 4).unwrap(),
                Saved {
                    name: MEMBERS[n],
                    sha256: (n + 1).to_string().repeat(64),
                },
            );
        }
    }
    Plan {
        id: "563f4779-1abd-4bee-8710-e2ee72af2db8".into(),
        previous: observed(old).map(|exists| exists.then(|| "a".repeat(64))),
        stage: BTreeMap::new(),
        replacement_order: vec![],
        numbered,
    }
}

#[test]
fn r596_every_live_layout_must_equal_a_strict_prefix_of_the_original_rotation() {
    // Enumerate every allowed choice of old and incoming family, and
    // compare all 256 possible pairs of directory membership masks with
    // a forward simulation of the two production loops.
    for old in [0, 1, 3, 5, 7, 9, 11, 13, 15] {
        for new in (1..16).step_by(2) {
            let plan = plan(old, new);
            let mut states = Vec::new();
            let (mut archive, mut visible) = (0, old);
            for bit in [1, 2, 4, 8] {
                if old & bit != 0 {
                    archive |= bit;
                    visible &= !bit;
                    states.push((archive, visible));
                }
            }
            for bit in [8, 4, 2, 1] {
                if new & bit != 0 {
                    visible |= bit;
                    states.push((archive, visible));
                }
            }
            assert_eq!(states.pop(), Some((old, new)));
            for previous in 0..16 {
                for rolling in 0..16 {
                    let actual = plan.partial_rotation(observed(previous), observed(rolling));
                    let expected = states.iter().position(|m| m == &(previous, rolling));
                    assert_eq!(
                        actual.as_ref().map(|p| p.completed_steps()),
                        expected.map(|i| i + 1),
                        "old={old} saved={new} archive={previous} rolling={rolling}"
                    );
                    if let Some(result) = actual {
                        assert_eq!(result.total_steps(), states.len() + 1);
                        assert!(result.completed_steps() < result.total_steps());
                        assert_eq!(result.pending_publish.last(), Some(&MEMBERS[0]));
                    }
                }
            }
        }
    }
}

#[test]
fn r596_sparse_ordinal_roles_keep_move_order_and_reverse_publication_order_independent() {
    let p = plan(11, 13);
    assert_eq!(p.numbered[&5].name, MEMBERS[3]);
    assert_eq!(p.numbered[&6].name, MEMBERS[2]);
    assert!(!p.numbered.contains_key(&7));
    assert_eq!(
        p.published_digest(MEMBERS[3]),
        Some("4".repeat(64).as_str())
    );
    assert!(p.published_digest(MEMBERS[1]).is_none());
    assert!(p.published_digest(NOTES[0]).is_none());
    let part = p.partial_rotation(observed(1), observed(10)).unwrap();
    assert_eq!(part.moved, [MEMBERS[0]]);
    assert_eq!(part.remaining_old, [MEMBERS[1], MEMBERS[3]]);
    assert!(part.published.is_empty());
    assert_eq!(part.pending_publish, [MEMBERS[3], MEMBERS[2], MEMBERS[0]]);
    let copy = p.partial_rotation(observed(11), observed(8)).unwrap();
    assert_eq!(copy.moved, [MEMBERS[0], MEMBERS[1], MEMBERS[3]]);
    assert!(copy.remaining_old.is_empty());
    assert_eq!(copy.published, [MEMBERS[3]]);
    assert_eq!(copy.pending_publish, [MEMBERS[2], MEMBERS[0]]);
    assert_eq!(copy.completed_steps(), 4);
    assert_eq!(copy.total_steps(), 6);
}

#[test]
fn r596_initial_complete_ambiguous_or_out_of_order_sets_cannot_claim_a_checkpoint() {
    let p = plan(15, 15);
    for (retired, rolling) in [
        (0, 15),
        (15, 15),
        (0, 0),
        (1, 15),
        (4, 11),
        (3, 8),
        (7, 12),
        (15, 2),
        (15, 1),
        (15, 10),
    ] {
        assert!(
            p.partial_rotation(observed(retired), observed(rolling))
                .is_none()
        );
    }
    // A first ever backup may have published a sidecar but no previous
    // database. An empty folder alone still establishes no work.
    let none = plan(0, 3);
    assert!(none.partial_rotation(observed(0), observed(0)).is_none());
    assert!(none.partial_rotation(observed(0), observed(2)).is_some());
    assert!(none.partial_rotation(observed(1), observed(2)).is_none());
    assert!(
        plan(2, 1)
            .partial_rotation(observed(2), observed(0))
            .is_none()
    );
    assert!(
        plan(1, 2)
            .partial_rotation(observed(1), observed(0))
            .is_none()
    );
    let mut fork = plan(1, 3);
    fork.numbered.insert(
        6,
        Saved {
            name: MEMBERS[1],
            sha256: "f".repeat(64),
        },
    );
    assert!(fork.partial_rotation(observed(1), observed(0)).is_none());
}

#[test]
fn r596_ordered_evidence_separates_empty_phases_identical_hashes_and_newly_published_copies() {
    let mut p = plan(15, 15);
    for member in p.numbered.values_mut() {
        member.sha256 = "a".repeat(64);
    }
    let mut keys = std::collections::BTreeSet::new();
    for (moved, visible) in [
        (1, 14),
        (3, 12),
        (7, 8),
        (15, 0),
        (15, 8),
        (15, 12),
        (15, 14),
    ] {
        let current = p
            .partial_rotation(observed(moved), observed(visible))
            .unwrap();
        let mut proof = Vec::new();
        current.bind(&mut proof);
        assert!(proof.starts_with(b"taomni.profile-privacy.partial-rotation.v1\0"));
        assert!(keys.insert(proof));
    }
    assert_eq!(keys.len(), 7);
}

#[path = "published_rotation_tests.rs"]
mod published;
