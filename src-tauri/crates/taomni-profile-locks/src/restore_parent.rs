//! Only the selected restore directory may lose read sharing. Its
//! previous Agent family must already be private. Numbered rollback
//! siblings have unknown business ownership and are guards only.
use crate::{
    previous_agent::{Names, PreviousCopy, valid_id},
    safety_copy::{MEMBERS, State},
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_ROLLBACK: usize = 256;
pub(crate) const PREVIOUS: &str = "previous-agent";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreParents {
    pub parents: Vec<RestoreParent>,
    pub empty: usize,
    pub blocked: usize,
    pub needs_previous: usize,
    pub backups_read_shared: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreParent {
    pub id: String,
    pub database_bytes: u64,
    pub files: Vec<&'static str>,
    pub numbered_files: usize,
    pub numbered_bytes: u64,
    pub change_directory: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Candidates {
    pub names: Names,
    ambiguous: BTreeSet<String>,
}

impl Candidates {
    pub(crate) fn add(&mut self, name: Option<&str>) -> Option<()> {
        self.names.collect(name)?;
        if let Some(name) = name {
            let normalized = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
            if normalized != name
                && let Some(id) = normalized
                    .strip_prefix("restore-")
                    .filter(|id| valid_id(id))
            {
                self.ambiguous.insert(id.to_owned());
            }
        }
        Some(())
    }
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.names.ids.contains(id) && !self.ambiguous.contains(id)
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Members {
    archive: bool,
    numbers: BTreeSet<u32>,
}

impl Members {
    pub(crate) fn add(&mut self, name: &str) -> Option<()> {
        if name == PREVIOUS {
            return (!std::mem::replace(&mut self.archive, true)).then_some(());
        }
        // The journal indexes all destinations, including absent files.
        // Sparse ordinals are legitimate. They do not identify an Agent.
        let n = name.parse::<u32>().ok()?;
        if name != n.to_string() || self.numbers.len() >= MAX_ROLLBACK || !self.numbers.insert(n) {
            return None;
        }
        Some(())
    }
    // The current direct restore format has at most three families of
    // four entries. Keep gaps and leave every ordinal unattributed.
    pub(crate) fn unattributed(self) -> Option<BTreeSet<u32>> {
        (!self.archive && self.numbers.last().is_some_and(|&n| n < 12)).then_some(self.numbers)
    }

    pub(crate) fn finish(self) -> Option<BTreeSet<u32>> {
        self.archive.then_some(self.numbers)
    }
}

pub(crate) fn prepare(
    copy: PreviousCopy,
    backups: State,
    parent: State,
    members: &BTreeMap<u32, u64>,
) -> Option<RestoreParent> {
    if !valid_id(&copy.id)
        || backups != State::Private
        || !parent.present()
        || copy.outer_read_shared != (parent == State::SharedRead)
        || copy.changes()
        || copy.files.first() != Some(&MEMBERS[0])
        || copy.database_bytes == 0
        || members.len() > MAX_ROLLBACK
    {
        return None;
    }
    let mut names = MEMBERS.into_iter();
    for name in &copy.files {
        if !names.any(|item| item == *name) {
            return None;
        }
    }
    Some(RestoreParent {
        id: copy.id,
        database_bytes: copy.database_bytes,
        files: copy.files,
        numbered_files: members.len(),
        numbered_bytes: members
            .values()
            .try_fold(0u64, |sum, n| sum.checked_add(*n))?,
        change_directory: parent == State::SharedRead,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use State::*;
    const ID: &str = "a5c9a105-38d0-4c91-be98-870558f94673";

    #[test]
    fn r2811_unattributed_numbers_never_admit_a_previous_family_or_other_names() {
        let set = |input: &[&str]| {
            let mut entries = Members::default();
            for name in input {
                entries.add(name)?;
            }
            entries.unattributed()
        };
        assert_eq!(set(&["11", "0", "4"]), Some(BTreeSet::from([0, 4, 11])));
        assert_eq!(set(&["3"]), Some(BTreeSet::from([3])));
        assert_eq!(set(&[]), None);
        for name in [
            PREVIOUS,
            "0",
            "00",
            "1.",
            "1 ",
            "12",
            "4294967295",
            "2:stream",
            "other",
            "orchestration.db",
        ] {
            assert_eq!(set(&["0", name]), None, "{name}");
        }
    }

    fn previous() -> PreviousCopy {
        PreviousCopy {
            id: ID.into(),
            database_bytes: 128,
            files: vec![MEMBERS[0], MEMBERS[2]],
            change_files: vec![],
            change_directory: false,
            outer_read_shared: true,
        }
    }

    #[test]
    fn r546_container_names_require_the_original_canonical_id_and_reject_ambiguous_owners() {
        let mut names = Candidates::default();
        let key = format!("restore-{ID}");
        names.add(Some(&key)).unwrap();
        assert!(names.contains(ID));
        assert!(!names.contains("latest"));
        assert!(!names.contains(&key));
        let other = "00000000-0000-4000-b000-000000000001";
        names.add(Some(&format!("restore-{other}"))).unwrap();
        names.add(Some(&key.to_ascii_uppercase())).unwrap();
        assert!(!names.contains(ID));
        assert!(names.contains(other));
        names.add(Some(&format!("restore-{other}. "))).unwrap();
        assert!(!names.contains(other));
        assert_eq!(names.names.invalid, 2);
    }

    #[test]
    fn r546_sparse_ordinals_are_guards_and_never_permit_other_names_or_unbounded_enumeration() {
        let mut names = Members::default();
        names.add("10").unwrap();
        assert!(names.finish().is_none());
        let mut names = Members::default();
        names.add(PREVIOUS).unwrap();
        names.add("8").unwrap();
        names.add("0").unwrap();
        for bad in [
            "",
            "8",
            "Previous-Agent",
            PREVIOUS,
            "08",
            "1.",
            "-2",
            "+2",
            "2:stream",
            "3/4",
            " 0",
            "1 ",
            "0000",
            "4294967296",
            "orchestration.db",
            "unknown",
        ] {
            assert!(names.add(bad).is_none(), "{bad}");
        }
        assert_eq!(names.finish().unwrap(), BTreeSet::from([0, 8]));
        let mut names = Members::default();
        names.add(PREVIOUS).unwrap();
        for index in 0..MAX_ROLLBACK {
            names.add(&index.to_string()).unwrap();
        }
        assert!(names.add(&MAX_ROLLBACK.to_string()).is_none());
        assert_eq!(names.finish().unwrap().len(), MAX_ROLLBACK);
    }

    #[test]
    fn r546_an_outer_name_without_an_already_private_previous_database_never_authorizes_repair() {
        let numbers = BTreeMap::from([(8, 0), (11, 2048)]);
        for copy in [
            PreviousCopy {
                database_bytes: 0,
                ..previous()
            },
            PreviousCopy {
                files: vec![],
                ..previous()
            },
            PreviousCopy {
                files: vec![MEMBERS[1]],
                ..previous()
            },
            PreviousCopy {
                files: vec![MEMBERS[0], MEMBERS[0]],
                ..previous()
            },
            PreviousCopy {
                files: vec![MEMBERS[0], "unknown"],
                ..previous()
            },
            PreviousCopy {
                files: vec![MEMBERS[0], MEMBERS[3], MEMBERS[2]],
                ..previous()
            },
            PreviousCopy {
                change_directory: true,
                ..previous()
            },
            PreviousCopy {
                change_files: vec![MEMBERS[0]],
                ..previous()
            },
            PreviousCopy {
                outer_read_shared: false,
                ..previous()
            },
            PreviousCopy {
                id: "wrong".into(),
                ..previous()
            },
        ] {
            assert!(prepare(copy, Private, SharedRead, &numbers).is_none());
        }
        for (backups, outer) in [
            (Missing, Private),
            (Private, Missing),
            (SharedRead, SharedRead),
            (SharedRead, Private),
        ] {
            assert!(prepare(previous(), backups, outer, &numbers).is_none());
        }
    }

    #[test]
    fn r546_exact_guard_totals_are_bounded_and_only_the_outer_directory_can_need_change() {
        let numbers = BTreeMap::from([(3, 0), (9, 8192), (21, 4)]);
        let plan = prepare(previous(), Private, SharedRead, &numbers).unwrap();
        assert_eq!(plan.numbered_files, 3);
        assert_eq!(plan.numbered_bytes, 8196);
        assert!(plan.change_directory);
        let mut next = previous();
        next.outer_read_shared = false;
        let fresh = prepare(next, Private, Private, &numbers).unwrap();
        assert_eq!(
            fresh,
            RestoreParent {
                change_directory: false,
                ..plan
            }
        );
        assert!(prepare(previous(), Private, SharedRead, &BTreeMap::new()).is_some());
        let overflow = BTreeMap::from([(0, u64::MAX), (1, 1)]);
        assert!(prepare(previous(), Private, SharedRead, &overflow).is_none());
        let excess = (0..=MAX_ROLLBACK as u32).map(|i| (i, 2)).collect();
        assert!(prepare(previous(), Private, SharedRead, &excess).is_none());
        assert_eq!(RestoreParents::default().parents.len(), 0);
    }
}
