use super::*;

#[test]
fn r626_every_complete_agent_pair_has_one_terminal_inventory_outside_the_partial_scope() {
    let mut layouts = 0;
    let mut accepted = 0;
    for old in [0, 1, 3, 5, 7, 9, 11, 13, 15] {
        for new in (1..16).step_by(2) {
            let p = plan(old, new);
            for retired in 0..16 {
                for visible in 0..16 {
                    layouts += 1;
                    let actual = p.published_rotation(observed(retired), observed(visible));
                    assert_eq!(
                        actual.is_some(),
                        (old, new) == (retired, visible),
                        "expected={old}/{new}, observed={retired}/{visible}"
                    );
                    if let Some(v) = actual {
                        accepted += 1;
                        assert!(
                            p.partial_rotation(observed(retired), observed(visible))
                                .is_none()
                        );
                        assert!(v.remaining_old.is_empty() && v.pending_publish.is_empty());
                        assert_eq!(v.completed_steps(), v.total_steps());
                        assert_eq!(
                            v.total_steps(),
                            (old.count_ones() + new.count_ones()) as usize
                        );
                        assert_eq!(v.published.last(), Some(&MEMBERS[0]));
                        let ordered = |bits| {
                            MEMBERS
                                .into_iter()
                                .enumerate()
                                .filter_map(|(i, n)| (observed(bits)[i]).then_some(n))
                                .collect::<Vec<_>>()
                        };
                        let mut reversed = ordered(new);
                        reversed.reverse();
                        assert_eq!(v.moved, ordered(old));
                        assert_eq!(v.published, reversed);
                    }
                }
            }
        }
    }
    assert_eq!(layouts, 18432);
    assert_eq!(accepted, 72);
}

#[test]
fn r626_matching_hashes_cannot_replace_a_role_or_authorize_an_incomplete_publication() {
    let mut p = plan(5, 11);
    for entry in p.numbered.values_mut() {
        entry.sha256 = "a".repeat(64)
    }
    let current = p.published_rotation(observed(5), observed(11)).unwrap();
    assert_eq!(current.moved, [MEMBERS[0], MEMBERS[2]]);
    assert_eq!(current.published, [MEMBERS[3], MEMBERS[1], MEMBERS[0]]);
    assert!(p.published_rotation(observed(3), observed(11)).is_none());
    assert!(p.published_rotation(observed(5), observed(7)).is_none());
    p.numbered.insert(
        11,
        Saved {
            name: MEMBERS[1],
            sha256: "a".repeat(64),
        },
    );
    assert!(p.published_rotation(observed(5), observed(11)).is_none());
    for (old, new) in [(2, 1), (1, 0), (8, 2), (0, 0), (0, 14)] {
        let p = plan(old, new);
        assert!(p.published_rotation(observed(old), observed(new)).is_none());
    }
}

#[test]
fn r626_publication_proof_separates_an_empty_prior_family_counts_and_complementary_files() {
    let evidence = |p: &RotationProgress, count| {
        let mut raw = Vec::new();
        p.bind_publication(count, &mut raw);
        raw
    };
    let full = plan(0, 1)
        .published_rotation(observed(0), observed(1))
        .unwrap();
    assert_eq!(full.completed_steps(), 1);
    let canonical = evidence(&full, 0);
    let mut partial = Vec::new();
    full.bind(&mut partial);
    assert_ne!(canonical, partial);
    assert_ne!(canonical, evidence(&full, 1));
    let left = plan(3, 5)
        .published_rotation(observed(3), observed(5))
        .unwrap();
    let right = plan(5, 3)
        .published_rotation(observed(5), observed(3))
        .unwrap();
    assert_eq!(left.completed_steps(), right.completed_steps());
    assert_ne!(evidence(&left, 0), evidence(&right, 0));
    let same_total = plan(0, 15)
        .published_rotation(observed(0), observed(15))
        .unwrap();
    assert_ne!(evidence(&left, 0), evidence(&same_total, 0));
}

#[test]
fn r626_only_matching_non_agent_compatibility_slots_in_original_order_can_be_visible() {
    let mut p = plan(0, 1);
    for family in [NOTES, SESSION] {
        p.stage.insert(family[0], ("a".repeat(64), 2));
    }
    for (index, name) in [
        (1, NOTES[3]),
        (3, NOTES[1]),
        (8, SESSION[0]),
        (10, SESSION[2]),
    ] {
        p.numbered.insert(
            index,
            Saved {
                name,
                sha256: "a".repeat(64),
            },
        );
    }
    let order = [NOTES[0], NOTES[3], NOTES[1], SESSION[0], SESSION[2]];
    for mask in 0usize..32 {
        let seen = |name: &str| {
            order
                .iter()
                .enumerate()
                .any(|(i, n)| *n == name && mask & (1 << i) != 0)
        };
        let expected = (0..=5).find(|n| (1usize << n) - 1 == mask);
        assert_eq!(p.companion_prefix(seen), expected, "{mask}");
    }
    for unknown in [NOTES[2], SESSION[1], SESSION[3]] {
        assert_eq!(p.companion_prefix(|name| name == unknown), None);
    }
    p.numbered.insert(
        11,
        Saved {
            name: SESSION[2],
            sha256: "b".repeat(64),
        },
    );
    assert_eq!(p.companion_prefix(|_| false), None);
    p.numbered.remove(&11);
    p.stage.remove(SESSION[0]);
    assert_eq!(p.companion_prefix(|_| false), None);
}

#[test]
fn r626_unrelated_private_families_never_count_as_published_or_selectable_agent_files() {
    let mut p = plan(1, 1);
    p.stage.insert(NOTES[0], ("a".repeat(64), 7));
    assert_eq!(p.companion_prefix(|name| SESSION.contains(&name)), Some(0));
    assert_eq!(p.companion_prefix(|_| false), Some(0));
    assert_eq!(
        p.companion_prefix(|name| SESSION.contains(&name) || name == NOTES[0]),
        Some(1)
    );
    p.numbered.insert(
        11,
        Saved {
            name: "unknown.db",
            sha256: "e".repeat(64),
        },
    );
    assert_eq!(p.companion_prefix(|_| true), None);
    p.numbered.remove(&11);
    p.numbered.remove(&0);
    assert_eq!(p.companion_prefix(|name| name == NOTES[0]), None);
}
