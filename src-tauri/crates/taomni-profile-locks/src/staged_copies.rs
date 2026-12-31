//! A former Agent copy and a published Agent copy may have identical
//! names, lengths and bytes. Neither stands in for the other.
use super::{LIMIT, MEMBERS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFamily {
    Previous,
    Rolling,
}

impl CopyFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::Previous => "previous",
            Self::Rolling => "rolling",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyMember {
    pub family: CopyFamily,
    pub name: &'static str,
    pub bytes: u64,
    pub shared_read: bool,
}

impl CopyMember {
    pub(crate) fn matches(&self, family: CopyFamily, name: &str) -> bool {
        self.family == family && self.name == name
    }
}

// This is the verified rotation order. A previous family is optional.
// A published primary must exist. Its sidecars were published first.
pub(crate) fn complete(rows: &[CopyMember], old: &[&str], published: &[&str]) -> bool {
    ordered(old, false) && ordered(published, true) && layout(rows, old, published)
}

fn ordered(names: &[&str], reverse: bool) -> bool {
    if names.len() > MEMBERS.len() {
        return false;
    }
    let selected = MEMBERS.into_iter().filter(|name| names.contains(name));
    if reverse {
        names.last().copied() == Some(MEMBERS[0]) && selected.rev().eq(names.iter().copied())
    } else {
        names.first().is_none_or(|n| *n == MEMBERS[0]) && selected.eq(names.iter().copied())
    }
}

fn layout(rows: &[CopyMember], previous: &[&str], rolling: &[&str]) -> bool {
    let mut budget = LIMIT;
    let expected = previous
        .iter()
        .map(|name| (CopyFamily::Previous, *name))
        .chain(rolling.iter().map(|name| (CopyFamily::Rolling, *name)));
    rows.len() == previous.len() + rolling.len()
        && rows.iter().zip(expected).all(|(row, (family, name))| {
            if !row.matches(family, name) || (name == MEMBERS[0] && row.bytes == 0) {
                return false;
            }
            let Some(remaining) = budget.checked_sub(row.bytes) else {
                return false;
            };
            budget = remaining;
            true
        })
}

// Before any rotation the old Agent family is still entirely in rolling.
// A missing primary, undeclared sidecar, or swapped role is never a copy.
pub(crate) fn original_matches(
    rows: &[CopyMember],
    previous: [bool; 4],
    numbered: usize,
    guarded: usize,
    staged: usize,
) -> bool {
    if !previous[0]
        || !(1..=MEMBERS.len()).contains(&numbered)
        || !(1..=3).contains(&staged)
        || !(staged - 1..=4 * (staged - 1)).contains(&guarded)
    {
        return false;
    }
    let expected: Vec<_> = MEMBERS
        .into_iter()
        .zip(previous)
        .filter_map(|(name, present)| present.then_some(name))
        .collect();
    layout(rows, &[], &expected)
}

// The move prefix and publish prefix never coexist in the rolling folder.
// Before the last move, the visible suffix is old, in forward order.
// Afterwards only the new reverse prefix is visible. The new primary is
// necessarily still pending. Validate both whole lists, including holes.
pub(crate) fn rotation_matches(
    rows: &[CopyMember],
    progress: &super::progress::RotationProgress,
    numbered: usize,
    guarded: usize,
) -> bool {
    let super::progress::RotationProgress {
        moved,
        remaining_old,
        published,
        pending_publish,
    } = progress;
    if progress.completed_steps() == 0
        || progress.total_steps() > 2 * MEMBERS.len()
        || pending_publish.is_empty()
        || published.len() + pending_publish.len() != numbered
        || guarded > 8
        || (!remaining_old.is_empty() && !published.is_empty())
    {
        return false;
    }
    let old = [moved.as_slice(), remaining_old].concat();
    let new = [published.as_slice(), pending_publish].concat();
    let visible = if remaining_old.is_empty() {
        published
    } else {
        remaining_old
    };
    ordered(&old, false) && ordered(&new, true) && layout(rows, moved, visible)
}

pub(crate) fn publication_matches(
    rows: &[CopyMember],
    progress: &super::progress::RotationProgress,
    numbered: usize,
    guarded: usize,
    companions: usize,
) -> bool {
    progress.remaining_old.is_empty()
        && progress.pending_publish.is_empty()
        && progress.published.len() == numbered
        && guarded <= 8
        && companions <= guarded
        && complete(rows, &progress.moved, &progress.published)
}

pub(crate) fn protected(rows: &[CopyMember], chosen: CopyMember) -> Option<Vec<CopyMember>> {
    if !chosen.shared_read || !MEMBERS.contains(&chosen.name) {
        return None;
    }
    let mut after = rows.to_owned();
    let mut found = after
        .iter_mut()
        .filter(|file| file.matches(chosen.family, chosen.name));
    let only = found.next()?;
    if *only != chosen || found.next().is_some() {
        return None;
    }
    only.shared_read = false;
    Some(after)
}

// The final cleanup record is a different authority from a removal
// prefix. The original staging inventory must have been fully disposed.
pub(crate) fn closed_records(
    count: usize,
    commit: [u8; 32],
    stage: [u8; 32],
    cleanup: [u8; 32],
) -> bool {
    (1..=3).contains(&count)
        && ![commit, stage, cleanup].contains(&[0; 32])
        && commit != stage
        && commit != cleanup
        && stage != cleanup
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(family: CopyFamily, name: &'static str) -> CopyMember {
        CopyMember {
            family,
            name,
            bytes: 24,
            shared_read: true,
        }
    }

    #[test]
    fn r1461_original_rolling_layout_binds_each_hole_numbered_role_and_guarded_family() {
        for mask in 0..16 {
            let present: [bool; 4] = std::array::from_fn(|i| mask & (1 << i) != 0);
            let rows: Vec<_> = MEMBERS
                .into_iter()
                .zip(present)
                .filter_map(|(name, yes)| yes.then(|| member(CopyFamily::Rolling, name)))
                .collect();
            for staged in 0..=4 {
                for saved in 0..=5 {
                    for guards in 0..=9 {
                        let valid = present[0]
                            && (1..=4).contains(&saved)
                            && match staged {
                                1 => guards == 0,
                                2 => (1..=4).contains(&guards),
                                3 => (2..=8).contains(&guards),
                                _ => false,
                            };
                        assert_eq!(
                            original_matches(&rows, present, saved, guards, staged),
                            valid
                        );
                    }
                }
            }
            for i in 0..4 {
                let mut wrong = present;
                wrong[i] = !wrong[i];
                assert!(!original_matches(&rows, wrong, 1, 0, 1));
            }
        }
    }

    #[test]
    fn r1461_original_copy_never_uses_a_previous_role_or_a_second_approval() {
        let original = MEMBERS.map(|name| member(CopyFamily::Rolling, name));
        let valid = |v: &[CopyMember]| original_matches(v, [true; 4], 4, 2, 3);
        assert!(valid(&original));
        for index in 0..4 {
            let mut changed = original;
            changed[index].family = CopyFamily::Previous;
            assert!(!valid(&changed));
            assert_eq!(protected(&original, changed[index]), None);
            changed = original;
            changed.swap(index, (index + 1) % 4);
            assert!(!valid(&changed));
            let after = protected(&original, original[index]).unwrap();
            assert!(valid(&after));
            assert_eq!(protected(&after, original[index]), None);
            for (i, row) in after.iter().enumerate() {
                assert_eq!(row.shared_read, index != i);
                assert_eq!((row.bytes, row.name), (original[i].bytes, original[i].name));
            }
        }
        let mut bad = original;
        bad[0].bytes = 0;
        assert!(!valid(&bad));
        bad[0].bytes = LIMIT;
        assert!(!valid(&bad));
        bad[0].bytes = LIMIT - 3 * 24;
        assert!(valid(&bad));
    }

    #[test]
    fn r1401_partial_copies_cover_old_suffix_gap_and_new_reverse_prefix_exclusively() {
        use super::super::progress::RotationProgress;
        let [main, wal, shm, log] = MEMBERS;
        let prior = |name| member(CopyFamily::Previous, name);
        let rolling = |name| member(CopyFamily::Rolling, name);
        let mut p = RotationProgress {
            moved: vec![main],
            remaining_old: vec![wal, log],
            published: vec![],
            pending_publish: vec![shm, wal, main],
        };
        let old = [prior(main), rolling(wal), rolling(log)];
        assert!(rotation_matches(&old, &p, 3, 8));
        assert!(!rotation_matches(&old, &p, 2, 8));
        assert!(!rotation_matches(&old, &p, 3, 9));
        let mut wrong = old;
        wrong[1].family = CopyFamily::Previous;
        assert!(!rotation_matches(&wrong, &p, 3, 1));
        wrong = old;
        wrong[0].bytes = 0;
        assert!(!rotation_matches(&wrong, &p, 3, 1));
        wrong[0].bytes = LIMIT;
        assert!(!rotation_matches(&wrong, &p, 3, 1));
        p.published.push(p.pending_publish.remove(0));
        assert!(!rotation_matches(&old, &p, 3, 1));
        p.pending_publish.insert(0, p.published.pop().unwrap());
        p.moved.append(&mut p.remaining_old);
        let moved = [prior(main), prior(wal), prior(log)];
        assert!(rotation_matches(&moved, &p, 3, 0));
        assert!(!rotation_matches(&old, &p, 3, 0));
        p.published.push(p.pending_publish.remove(0));
        let mixed = [prior(main), prior(wal), prior(log), rolling(shm)];
        assert!(rotation_matches(&mixed, &p, 3, 2));
        p.published.push(p.pending_publish.remove(0));
        let both = [
            prior(main),
            prior(wal),
            prior(log),
            rolling(shm),
            rolling(wal),
        ];
        assert!(rotation_matches(&both, &p, 3, 2));
        let expected = protected(&both, rolling(wal)).unwrap();
        assert!(!expected[4].shared_read && expected[1].shared_read);
        p.moved.clear();
        assert!(rotation_matches(&both[3..], &p, 3, 2));
        p.published.swap(0, 1);
        assert!(!rotation_matches(&[rolling(wal), rolling(shm)], &p, 3, 2));
        p.published = vec![shm, shm];
        assert!(!rotation_matches(&[rolling(shm), rolling(shm)], &p, 3, 2));
        p.published = vec![shm, wal];
        p.pending_publish.clear();
        assert!(!rotation_matches(&both[3..], &p, 2, 2));
        p.published.clear();
        p.pending_publish = vec![main];
        assert!(!rotation_matches(&[], &p, 1, 0));
    }

    #[test]
    fn r1051_published_and_previous_files_keep_the_original_rotation_order_and_exact_budget() {
        let [main, wal, shm, log] = MEMBERS;
        let old = [main, shm];
        let new = [log, wal, main];
        let rows = [
            member(CopyFamily::Previous, main),
            member(CopyFamily::Previous, shm),
            member(CopyFamily::Rolling, log),
            member(CopyFamily::Rolling, wal),
            member(CopyFamily::Rolling, main),
        ];
        assert!(complete(&rows, &old, &new));
        assert!(complete(&rows[2..], &[], &new));
        assert!(!complete(&rows[1..], &[shm], &new));
        assert!(!complete(&rows[..4], &old, &[log, wal]));
        for i in 0..rows.len() {
            let mut changed = rows;
            changed[i].bytes = LIMIT;
            assert!(!complete(&changed, &old, &new));
            changed = rows;
            changed[i].bytes = 0;
            assert_eq!(complete(&changed, &old, &new), changed[i].name != main);
            for j in 0..i {
                changed = rows;
                changed.swap(i, j);
                assert!(!complete(&changed, &old, &new));
            }
        }
        assert!(!complete(&rows, &[main, main], &new));
        assert!(!complete(&rows, &old, &[wal, log, main]));
        assert!(!complete(&rows, &old, &["notes.db", wal, main]));
    }

    #[test]
    fn r1051_equal_file_names_and_bytes_still_require_one_exact_read_shared_role() {
        let pair = [
            member(CopyFamily::Previous, MEMBERS[0]),
            member(CopyFamily::Rolling, MEMBERS[0]),
        ];
        for mask in 0..4 {
            let mut rows = pair;
            for (i, r) in rows.iter_mut().enumerate() {
                r.shared_read = mask & (1 << i) != 0;
            }
            for (i, choice) in pair.iter().enumerate() {
                let outcome = protected(&rows, *choice);
                assert_eq!(outcome.is_some(), rows[i].shared_read);
                if let Some(after) = outcome {
                    assert!(!after[i].shared_read);
                    assert_eq!(after[1 - i], rows[1 - i]);
                    assert!(protected(&after, *choice).is_none());
                }
            }
        }
        let mut invalid = pair[0];
        invalid.bytes += 1;
        assert!(protected(&pair, invalid).is_none());
        assert!(protected(&[pair[0], pair[0]], pair[0]).is_none());
        assert!(protected(&pair, member(CopyFamily::Previous, "notes.db")).is_none());
        assert!(
            protected(
                &pair,
                CopyMember {
                    shared_read: false,
                    ..pair[1]
                }
            )
            .is_none()
        );
    }

    #[test]
    fn r1141_after_cleanup_requires_the_exact_original_inventory_and_three_distinct_records() {
        let keys = [[1; 32], [2; 32], [3; 32]];
        for count in 0..=4 {
            assert_eq!(
                closed_records(count, keys[0], keys[1], keys[2]),
                (1..=3).contains(&count)
            );
            for i in 0..3 {
                for wrong in [[0; 32], keys[(i + 1) % 3], keys[(i + 2) % 3]] {
                    let mut changed = keys;
                    changed[i] = wrong;
                    assert!(!closed_records(count, changed[0], changed[1], changed[2]));
                }
            }
        }
    }

    #[test]
    fn r1321_both_agent_generations_must_be_complete_before_a_published_copy_decision() {
        let mut plan = super::super::progress::RotationProgress {
            moved: vec![MEMBERS[0]],
            remaining_old: vec![],
            published: vec![MEMBERS[1], MEMBERS[0]],
            pending_publish: vec![],
        };
        let rows = [
            member(CopyFamily::Previous, MEMBERS[0]),
            member(CopyFamily::Rolling, MEMBERS[1]),
            member(CopyFamily::Rolling, MEMBERS[0]),
        ];
        assert!(publication_matches(&rows, &plan, 2, 0, 0));
        for guarded in 0..=9 {
            for matched in 0..=9 {
                assert_eq!(
                    publication_matches(&rows, &plan, 2, guarded, matched),
                    guarded <= 8 && matched <= guarded
                );
            }
        }
        assert!(!publication_matches(&rows[1..], &plan, 2, 0, 0));
        assert!(!publication_matches(&rows, &plan, 1, 0, 0));
        plan.pending_publish.push(MEMBERS[3]);
        assert!(!publication_matches(&rows, &plan, 2, 0, 0));
        plan.pending_publish.clear();
        plan.remaining_old.push(MEMBERS[3]);
        assert!(!publication_matches(&rows, &plan, 2, 0, 0));
        plan.remaining_old.clear();
        plan.published.swap(0, 1);
        assert!(!publication_matches(&rows, &plan, 2, 0, 0));
    }
}
