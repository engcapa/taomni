use super::*;

fn empty((mut plan, mut review): (Plan, InputReview)) -> (Plan, InputReview) {
    plan.previous = Default::default();
    review.rolling.clear();
    assert!(review.consistent_empty(&plan));
    assert!(!review.consistent(&plan));
    (plan, review)
}

#[test]
fn r1521_four_recorded_roles_match_only_the_exact_observed_sparse_vector() {
    let slots = |bits: u8| std::array::from_fn(|i| bits & (1 << i) != 0);
    for original in 0..16 {
        for current in 0..16 {
            let expected = match (original, current) {
                (0, 0) => Some(Prior::Empty),
                (n, m) if n == m && n & 1 == 1 => Some(Prior::Saved),
                _ => None,
            };
            assert_eq!(prior_layout(slots(original), slots(current)), expected);
        }
    }
}

#[test]
fn r1521_lost_primary_or_lost_entire_prior_family_cannot_switch_to_empty_review() {
    for (plan, mut review) in [fixture(), prefix()] {
        assert!(!review.consistent_empty(&plan));
        review.rolling.remove(0);
        assert!(!review.consistent(&plan));
        assert!(!review.consistent_empty(&plan));
        review.rolling.clear();
        assert!(!review.consistent(&plan));
        assert!(!review.consistent_empty(&plan));
    }
}

#[test]
fn r1521_occupied_originally_empty_role_is_rejected_for_every_precommit_phase() {
    for (plan, mut review) in [empty(fixture()), empty(prefix())] {
        for name in MEMBERS {
            let mut copy = fixture().1.rolling[0];
            copy.name = name;
            review.rolling = vec![copy];
            assert!(!review.consistent_empty(&plan));
            assert!(!review.consistent(&plan));
        }
    }
}

#[test]
fn r1521_empty_first_review_changes_only_one_exact_shared_input_per_new_inventory() {
    for (plan, mut review) in [empty(fixture()), empty(prefix())] {
        let before = review.evidence(b"original");
        let active = review.inputs[0];
        let staged = *review.inputs.last().unwrap();
        let mut wrong = staged;
        wrong.bytes += 1;
        assert!(review.expected(wrong).is_none());
        let next = review.expected(staged).unwrap();
        assert!(next.consistent_empty(&plan));
        assert_eq!(next.numbered, review.numbered);
        assert!(next.rolling.is_empty());
        assert!(next.expected(staged).is_none());
        assert_eq!(next.inputs[0], active);
        assert_ne!(next.evidence(b"original"), before);
        review = next.expected(active).unwrap();
        assert!(review.consistent_empty(&plan));
        assert!(review.inputs[1].shared_read);
    }
}

#[test]
fn r1521_distinct_approval_evidence_covers_each_empty_role_and_pinned_sibling() {
    let old = fixture().1.evidence(b"same");
    assert!(old.starts_with(b"taomni.agent.uncommitted-inputs.v1\0"));
    let first = empty(fixture()).1;
    let proof = first.evidence(b"same");
    assert!(proof.starts_with(b"taomni.agent.empty-rolling-inputs.v1\0"));
    assert_ne!(proof, old);
    assert_ne!(proof, first.evidence(b"sibling changed"));
    assert_ne!(proof, empty(prefix()).1.evidence(b"same"));
}

#[test]
fn r1521_first_inputs_keep_staged_primary_and_every_saved_guard_bounded() {
    for (plan, view) in [empty(fixture()), empty(prefix())] {
        for count in [0, 1, 3, 4, usize::MAX] {
            let mut changed = view.clone();
            changed.staged_files = count;
            assert!(!changed.consistent_empty(&plan));
        }
        for count in [0, 2, 5, usize::MAX] {
            let mut changed = view.clone();
            changed.numbered.guarded_files = count;
            assert!(!changed.consistent_empty(&plan));
        }
        let mut changed = view.clone();
        changed.numbered.members.reverse();
        assert!(!changed.consistent_empty(&plan));
        changed = view.clone();
        changed.inputs.pop();
        assert!(!changed.consistent_empty(&plan));
    }
}

#[test]
fn r1521_first_inputs_preserve_independent_replacement_order_and_original_hash_rules() {
    let (mut plan, view) = empty(prefix());
    plan.replacement_order.reverse();
    assert!(!view.consistent_empty(&plan));
    plan.replacement_order.reverse();
    plan.stage.get_mut(MEMBERS[0]).unwrap().0 = plan.numbered[&0].sha256.clone();
    assert!(!view.consistent_empty(&plan));
    let (plan, mut view) = empty(prefix());
    let progress = view.replacement.as_mut().unwrap();
    progress.removed.push("desktop:wal");
    assert!(!view.consistent_empty(&plan));
}
