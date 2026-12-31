use super::*;
#[path = "first_input_tests.rs"]
mod first;
use crate::committed_journal::{JournalMember, SESSION, Saved, staged_copies::CopyFamily};

fn active(name: &'static str, bytes: u64) -> InputMember {
    InputMember {
        source: InputSource::Active,
        name,
        bytes,
        shared_read: true,
    }
}

fn fixture() -> (Plan, InputReview) {
    let id = "890543b1-ea1c-466a-96ad-dbb8cd29fea1".to_owned();
    let plan = Plan {
        id: id.clone(),
        stage: [
            (MEMBERS[0], ("a".repeat(64), 6)),
            (SESSION[0], ("b".repeat(64), 6)),
        ]
        .into(),
        replacement_order: vec![MEMBERS[0], SESSION[0]],
        previous: [Some("c".repeat(64)), Some("d".repeat(64)), None, None],
        numbered: [
            (
                0,
                Saved {
                    name: MEMBERS[0],
                    sha256: "e".repeat(64),
                },
            ),
            (
                3,
                Saved {
                    name: MEMBERS[1],
                    sha256: "f".repeat(64),
                },
            ),
            (
                4,
                Saved {
                    name: SESSION[0],
                    sha256: "0".repeat(64),
                },
            ),
        ]
        .into(),
    };
    let numbered = JournalReview {
        id,
        guarded_files: 1,
        members: vec![
            JournalMember {
                ordinal: 0,
                name: MEMBERS[0],
                bytes: 7,
                change: true,
            },
            JournalMember {
                ordinal: 3,
                name: MEMBERS[1],
                bytes: 5,
                change: true,
            },
        ],
    };
    let review = InputReview {
        phase: InputPhase::Unchanged,
        staged_files: 2,
        numbered,
        inputs: vec![
            active(MEMBERS[0], 7),
            active(MEMBERS[1], 5),
            InputMember {
                source: InputSource::Staged,
                ..active(MEMBERS[0], 6)
            },
        ],
        rolling: MEMBERS[..2]
            .iter()
            .map(|&name| CopyMember {
                family: CopyFamily::Rolling,
                name,
                bytes: 11,
                shared_read: true,
            })
            .collect(),
        replacement: None,
    };
    assert!(review.consistent(&plan));
    (plan, review)
}

fn prefix() -> (Plan, InputReview) {
    let (plan, mut review) = fixture();
    review.phase = InputPhase::Replacing;
    review.inputs[0].bytes = 6;
    review.replacement = Some(ReplacementProgress {
        replaced: vec!["agent"],
        waiting: vec!["desktop"],
        removed: vec![],
        retained: vec!["agent:wal"],
        absent: vec![
            "agent:shm",
            "agent:journal",
            "desktop:wal",
            "desktop:shm",
            "desktop:journal",
        ],
    });
    assert!(review.consistent(&plan));
    (plan, review)
}

#[test]
fn r1511_original_inputs_are_independent_of_both_read_shared_witness_groups() {
    for (plan, review) in [fixture(), prefix()] {
        let mut next = review.clone();
        for &member in &review.inputs {
            let done = next.expected(member).unwrap();
            assert!(done.consistent(&plan));
            assert_eq!(done.numbered, review.numbered);
            assert_eq!(done.rolling, review.rolling);
            assert_ne!(done.evidence(b"sid"), next.evidence(b"sid"));
            assert!(done.expected(member).is_none());
            next = done;
        }
        assert!(next.inputs.iter().all(|r| !r.shared_read));
    }
}

#[test]
fn r1511_same_bytes_and_name_do_not_authorize_both_input_locations() {
    let (plan, review) = prefix();
    let [primary, side, staged] = review.inputs[..] else {
        panic!()
    };
    assert_eq!(primary.bytes, staged.bytes);
    for (target, other) in [(primary, staged), (staged, primary)] {
        let done = review.expected(target).unwrap();
        assert!(done.consistent(&plan));
        assert!(done.inputs.contains(&other));
        assert!(done.inputs.contains(&side));
        assert!(!done.inputs.contains(&target));
        assert!(
            review
                .expected(InputMember { bytes: 7, ..target })
                .is_none()
        );
        assert!(
            review
                .expected(InputMember {
                    shared_read: false,
                    ..target
                })
                .is_none()
        );
    }
}

#[test]
fn r1511_only_the_declared_forward_prefix_can_lose_an_active_sidecar() {
    let (plan, mut view) = prefix();
    view.inputs.remove(1);
    assert!(!view.consistent(&plan));
    let p = view.replacement.as_mut().unwrap();
    p.removed = std::mem::take(&mut p.retained);
    assert!(view.consistent(&plan));
    let p = view.replacement.as_mut().unwrap();
    p.replaced.append(&mut p.waiting);
    assert!(view.consistent(&plan));
    view.inputs.insert(1, active(MEMBERS[1], 5));
    assert!(!view.consistent(&plan));
}

#[test]
fn r1511_prefix_rejects_holes_wrong_family_order_and_retained_wal_before_later_replacement() {
    let (mut plan, mut review) = prefix();
    plan.replacement_order.reverse();
    assert!(!review.consistent(&plan));
    plan.replacement_order.reverse();
    let p = review.replacement.as_mut().unwrap();
    p.replaced.append(&mut p.waiting);
    assert!(!review.consistent(&plan));
    let p = review.replacement.as_mut().unwrap();
    p.waiting.push(p.replaced.pop().unwrap());
    p.absent.swap(1, 2);
    assert!(!review.consistent(&plan));
}

#[test]
fn r1511_refuse_ambiguous_primaries_and_count_only_plans() {
    for (mut plan, view) in [fixture(), prefix()] {
        let original = plan.stage.clone();
        plan.stage.get_mut(MEMBERS[0]).unwrap().0 = plan.numbered[&0].sha256.clone();
        assert!(!view.consistent(&plan));
        plan.stage = original;
        plan.stage.get_mut(SESSION[0]).unwrap().0 = "a".repeat(64);
        assert!(!view.consistent(&plan));
        plan.stage.get_mut(SESSION[0]).unwrap().0 = "b".repeat(64);
        plan.replacement_order[1] = MEMBERS[0];
        assert!(!view.consistent(&plan));
        plan.replacement_order.clear();
        assert!(!view.consistent(&plan));
    }
}

#[test]
fn r1511_new_stage_cannot_carry_the_original_phase_or_its_evidence() {
    let (plan, mut review) = fixture();
    let (_, new) = prefix();
    assert_ne!(review.evidence(b"proof"), new.evidence(b"proof"));
    review.phase = InputPhase::Replacing;
    assert!(!review.consistent(&plan));
    review.replacement = new.replacement;
    assert!(!review.consistent(&plan));
    review.inputs[0].bytes = 6;
    assert!(review.consistent(&plan));
    review.phase = InputPhase::Unchanged;
    assert!(!review.consistent(&plan));
}

#[test]
fn r1511_every_active_and_staged_slot_has_one_fixed_position_and_size() {
    let (plan, review) = fixture();
    for index in 0..3 {
        let mut changed = review.clone();
        let row = changed.inputs.remove(index);
        assert!(!changed.consistent(&plan));
        changed.inputs.insert(
            index,
            InputMember {
                bytes: row.bytes + 1,
                ..row
            },
        );
        assert!(!changed.consistent(&plan));
        changed.inputs[index] = row;
        changed.inputs.swap(index, (index + 1) % 3);
        assert!(!changed.consistent(&plan));
        changed.inputs.push(row);
        assert!(!changed.consistent(&plan));
        assert!(changed.expected(row).is_none());
    }
}

#[test]
fn r1511_reject_staged_sidecar_foreign_database_or_ordinal_substitution() {
    let (plan, mut view) = prefix();
    let original = view.inputs[2];
    for name in [
        MEMBERS[1],
        SESSION[0],
        "0",
        "../orchestration.db",
        "Orchestration.db",
    ] {
        let candidate = InputMember { name, ..original };
        view.inputs[2] = candidate;
        assert!(!view.consistent(&plan));
        assert!(view.expected(candidate).is_none());
    }
}

#[test]
fn r1511_saved_numbers_guards_and_old_copy_holes_must_all_match() {
    let (plan, view) = fixture();
    for issue in 0..9 {
        let mut changed = view.clone();
        match issue {
            0 => changed.numbered.guarded_files += 1,
            1 => changed.numbered.members[1].ordinal = 2,
            2 => changed.numbered.members[1].name = MEMBERS[3],
            3 => changed.numbered.id.push('a'),
            4 => changed.rolling[1].family = CopyFamily::Previous,
            5 => changed.rolling[1].name = MEMBERS[2],
            6 => changed.rolling.clear(),
            7 => changed.staged_files = 1,
            8 => changed.numbered.members[0].bytes = 0,
            _ => unreachable!(),
        }
        assert!(!changed.consistent(&plan));
    }
}

#[test]
fn r1511_owner_generation_pins_and_original_counts_bind_a_single_step() {
    let (_, review) = prefix();
    let initial = review.evidence(b"login+generation+handles");
    assert_ne!(initial, review.evidence(b"other-login+generation+handles"));
    for issue in 0..7 {
        let mut changed = review.clone();
        match issue {
            0 => changed.numbered.id.push('b'),
            1 => changed.inputs.swap(0, 2),
            2 => changed.numbered.guarded_files += 1,
            3 => changed.rolling.clear(),
            4 => changed.inputs[2].bytes += 1,
            5 => changed.replacement.as_mut().unwrap().retained.clear(),
            6 => changed.staged_files += 1,
            _ => unreachable!(),
        }
        assert_ne!(initial, changed.evidence(b"login+generation+handles"));
    }
}
