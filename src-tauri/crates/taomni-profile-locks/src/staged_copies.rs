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
    if old.len() > MEMBERS.len()
        || published.len() > MEMBERS.len()
        || rows.len() != old.len() + published.len()
        || old.first().is_some_and(|v| *v != MEMBERS[0])
        || published.last().copied() != Some(MEMBERS[0])
    {
        return false;
    }
    let mut budget = LIMIT;
    let expected = MEMBERS
        .into_iter()
        .filter(|n| old.contains(n))
        .map(|name| (CopyFamily::Previous, name))
        .chain(
            MEMBERS
                .into_iter()
                .rev()
                .filter(|n| published.contains(n))
                .map(|name| (CopyFamily::Rolling, name)),
        )
        .collect::<Vec<_>>();
    expected.len() == rows.len()
        && rows
            .iter()
            .zip(expected)
            .enumerate()
            .all(|(i, (row, (family, name)))| {
                let declared = if i < old.len() {
                    old[i]
                } else {
                    published[i - old.len()]
                };
                if !row.matches(family, name)
                    || name != declared
                    || (name == MEMBERS[0] && row.bytes == 0)
                {
                    return false;
                }
                let Some(remaining) = budget.checked_sub(row.bytes) else {
                    return false;
                };
                budget = remaining;
                true
            })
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
