//! Fixed roles for offline inspection of all remaining staged primaries.
//! No file path or name originating from an operator is opened directly.
use super::{MEMBERS, NOTES, REMAINDER_LIMIT, SESSION, StagePrefix};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primary {
    Notes,
    Agent,
    Sessions,
}

impl Primary {
    pub fn name(self) -> &'static str {
        match self {
            Self::Notes => NOTES[0],
            Self::Agent => MEMBERS[0],
            Self::Sessions => SESSION[0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member {
    pub primary: Primary,
    pub bytes: u64,
    pub shared_read: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    pub primaries: &'static [Primary],
    pub target: Primary,
    pub prefix: Option<StagePrefix>,
}

impl Layout {
    pub(crate) fn select(original: &[&str], partial: bool, target: Primary) -> Option<Self> {
        use Primary::*;
        let (primaries, prefix): (&'static [Primary], _) = match (original, partial) {
            (names, false) if names == [MEMBERS[0], SESSION[0]] => (&[Agent, Sessions], None),
            (names, false) if names == [NOTES[0], MEMBERS[0], SESSION[0]] => {
                (&[Notes, Agent, Sessions], None)
            }
            (names, true) if names == [NOTES[0], MEMBERS[0], SESSION[0]] => {
                let step = StagePrefix::from_names(original, 1)?;
                if step.removed != [NOTES[0]] || step.remaining != [MEMBERS[0], SESSION[0]] {
                    return None;
                }
                (&[Agent, Sessions], Some(step))
            }
            _ => return None,
        };
        primaries.contains(&target).then_some(Self {
            primaries,
            target,
            prefix,
        })
    }

    /// The ordinal-only reader pins every remaining staged primary. It
    /// never asks for write access to a staging member. The Agent file
    /// is last in the deletion sequence, including the one-file case.
    pub(crate) fn custody(original: &[&str], cleared: usize) -> Option<Self> {
        use Primary::*;
        if cleared == 0 && original != [MEMBERS[0]] {
            return Self::select(original, false, Agent);
        }
        let prefix = if cleared == 0 {
            None
        } else {
            Some(StagePrefix::from_names(original, cleared)?)
        };
        let primaries: &'static [Primary] = match prefix.map(|p| p.remaining) {
            None => &[Agent],
            Some(remaining) if remaining == [MEMBERS[0]] => &[Agent],
            Some(remaining) if remaining == [MEMBERS[0], SESSION[0]] => &[Agent, Sessions],
            _ => return None,
        };
        Some(Self {
            primaries,
            target: Agent,
            prefix,
        })
    }

    pub(crate) fn inspect(&self, rows: &[Member]) -> Option<Member> {
        if rows.len() != self.primaries.len() {
            return None;
        }
        let mut remaining = REMAINDER_LIMIT;
        for (row, role) in rows.iter().zip(self.primaries) {
            if row.primary != *role || row.bytes == 0 {
                return None;
            }
            remaining = remaining.checked_sub(row.bytes)?;
        }
        rows.iter().find(|row| row.primary == self.target).copied()
    }

    // Every other role must remain unchanged, including those still
    // shared for reading. They require their own subsequent decision.
    pub(crate) fn result(&self, rows: &[Member]) -> Option<Vec<Member>> {
        if !self.inspect(rows)?.shared_read {
            return None;
        }
        let mut next = rows.to_vec();
        next.iter_mut()
            .find(|m| m.primary == self.target)?
            .shared_read = false;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Primary::*;

    fn rows(layout: Layout, mask: u32) -> Vec<Member> {
        layout
            .primaries
            .iter()
            .enumerate()
            .map(|(i, role)| Member {
                primary: *role,
                bytes: (i as u64) + 1,
                shared_read: mask & (1 << i) != 0,
            })
            .collect()
    }

    #[test]
    fn r911_only_the_full_two_or_three_primary_package_and_one_original_prefix_can_be_reviewed() {
        let full = [Notes.name(), Agent.name(), Sessions.name()];
        for p in [Notes, Agent, Sessions] {
            let group = Layout::select(&full, false, p).unwrap();
            assert_eq!(group.primaries, [Notes, Agent, Sessions]);
            assert!(group.prefix.is_none());
            assert_eq!(Layout::select(&full[1..], false, p).is_some(), p != Notes);
            let partial = Layout::select(&full, true, p);
            assert_eq!(partial.is_some(), p != Notes);
            if let Some(remaining) = partial {
                assert_eq!(remaining.prefix.unwrap().removed, [Notes.name()]);
                assert_eq!(remaining.primaries, [Agent, Sessions]);
            }
            assert!(Layout::select(&full[1..], true, p).is_none());
        }
        for invalid in [
            vec![],
            vec![Agent.name()],
            vec![Agent.name(), Notes.name()],
            vec![Sessions.name(), Agent.name()],
            vec![Agent.name(), Agent.name()],
            vec![Agent.name(), "taomni.db-wal"],
            vec!["Notes.db", Agent.name(), Sessions.name()],
            vec!["../notes.db", Agent.name(), Sessions.name()],
        ] {
            for partial in [true, false] {
                assert!(Layout::select(&invalid, partial, Agent).is_none());
            }
        }
    }

    #[test]
    fn r911_every_read_sharing_combination_only_permits_one_explicit_change() {
        for partial in [true, false] {
            for p in [Notes, Agent, Sessions] {
                let Some(layout) =
                    Layout::select(&[Notes.name(), Agent.name(), Sessions.name()], partial, p)
                else {
                    continue;
                };
                let index = layout.primaries.iter().position(|m| *m == p).unwrap();
                for mask in 0..(1 << layout.primaries.len()) {
                    let before = rows(layout, mask);
                    assert_eq!(layout.inspect(&before).unwrap().primary, p);
                    if !before[index].shared_read {
                        assert_eq!(layout.result(&before), None);
                    } else {
                        let after = layout.result(&before).unwrap();
                        assert_eq!(after, rows(layout, mask & !(1 << index)));
                        assert_eq!(layout.result(&after), None);
                    }
                }
            }
        }
    }

    #[test]
    fn r911_an_incomplete_reordered_or_oversized_group_cannot_authorize_a_member() {
        let layout = Layout::select(&[Agent.name(), Sessions.name()], false, Agent).unwrap();
        let mut original = rows(layout, 3);
        original[1].bytes = REMAINDER_LIMIT - 1;
        assert!(layout.result(&original).is_some());
        for fault in 0..7 {
            let mut bad = original.clone();
            match fault {
                0 => bad[1].bytes += 1,
                1 => bad[1].bytes = 0,
                2 => bad[0].bytes = u64::MAX,
                3 => bad[0].primary = Notes,
                4 => bad.reverse(),
                5 => bad.truncate(1),
                _ => bad.push(bad[0]),
            }
            assert!(layout.inspect(&bad).is_none());
            assert!(layout.result(&bad).is_none());
        }
    }
}

#[cfg(test)]
mod custody_tests {
    use super::*;

    #[test]
    fn r961_pending_ordinal_supports_only_the_real_complete_sets_and_cleanup_prefixes() {
        let names = [NOTES[0], MEMBERS[0], SESSION[0]];
        for (original, removed, expected) in [
            (&names[1..2], 0, vec![Primary::Agent]),
            (&names[1..], 0, vec![Primary::Agent, Primary::Sessions]),
            (&names[1..], 1, vec![Primary::Agent]),
            (
                &names[..],
                0,
                vec![Primary::Notes, Primary::Agent, Primary::Sessions],
            ),
            (&names[..], 1, vec![Primary::Agent, Primary::Sessions]),
            (&names[..], 2, vec![Primary::Agent]),
        ] {
            let layout = Layout::custody(original, removed).unwrap();
            assert_eq!(layout.primaries, expected);
            assert_eq!(layout.target, Primary::Agent);
            assert_eq!(layout.prefix.map_or(0, |p| p.removed.len()), removed);
            if removed > 0 {
                assert_eq!(
                    layout.prefix.unwrap().remaining,
                    expected.iter().map(|p| p.name()).collect::<Vec<_>>()
                );
            }
        }
        for bad in [
            &[][..],
            &[SESSION[0]],
            &[MEMBERS[0], MEMBERS[0]],
            &[NOTES[0], MEMBERS[0]],
            &[SESSION[0], MEMBERS[0]],
            &[MEMBERS[0], SESSION[0], NOTES[0]],
        ] {
            for removed in 0..=3 {
                assert!(Layout::custody(bad, removed).is_none());
            }
        }
        assert!(Layout::custody(&names, 3).is_none());
        assert!(Layout::custody(&names[1..], 2).is_none());
        assert!(Layout::custody(&names[1..2], 1).is_none());
    }

    #[test]
    fn r961_ordinal_staging_observation_cannot_implicitly_expand_the_group_write_route() {
        let names = [MEMBERS[0], SESSION[0]];
        let layout = Layout::custody(&names, 1).unwrap();
        assert!(Layout::select(&names, true, Primary::Agent).is_none());
        assert!(Layout::select(&names[..1], false, Primary::Agent).is_none());
        let mut row = Member {
            primary: Primary::Agent,
            bytes: REMAINDER_LIMIT,
            shared_read: true,
        };
        assert_eq!(layout.inspect(&[row]), Some(row));
        assert_eq!(layout.inspect(&[row, row]), None);
        row.bytes += 1;
        assert_eq!(layout.inspect(&[row]), None);
        row.bytes = 1;
        row.primary = Primary::Sessions;
        assert_eq!(layout.inspect(&[row]), None);
    }
}
