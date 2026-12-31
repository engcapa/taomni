//! Fixed, ordered scope for the offline Agent profile. A missing member
//! remains part of the approval until the last handle has been checked.
use crate::safety_copy::State;

pub(crate) const PROFILE_FILES: [&str; 5] = [
    "orchestration.writer.lock",
    "orchestration.db",
    "orchestration.db-wal",
    "orchestration.db-shm",
    "orchestration.db-journal",
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    // None means the shared directory is outside the approval scope.
    directory: Option<bool>,
    members: [State; PROFILE_FILES.len()],
}

impl Plan {
    pub(crate) fn new(
        directory: Option<bool>,
        members: [State; PROFILE_FILES.len()],
    ) -> Option<Self> {
        if !members[1].present() && members[2..].iter().any(|s| s.present()) {
            return None;
        }
        Some(Self { directory, members })
    }

    pub(crate) fn file_changes(&self) -> impl Iterator<Item = (usize, &'static str)> + '_ {
        PROFILE_FILES
            .into_iter()
            .enumerate()
            .filter(|(i, _)| self.members[*i] == State::SharedRead)
    }

    pub(crate) fn changes(&self) -> Vec<&'static str> {
        std::iter::once(".")
            .filter(|_| self.directory == Some(true))
            .chain(self.file_changes().map(|(_, name)| name))
            .collect()
    }

    pub(crate) fn snapshot(&self) -> Vec<u8> {
        let mut bytes = b"taomni.agent.profile.v2\0".to_vec();
        bytes.push(match self.directory {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        });
        for (name, state) in PROFILE_FILES.into_iter().zip(self.members) {
            bytes.extend_from_slice(name.as_bytes());
            bytes.push(0);
            bytes.push(match state {
                State::Missing => 0,
                State::Private => 1,
                State::SharedRead => 2,
            });
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use State::{Missing, Private, SharedRead};

    #[test]
    fn r1231_only_confirmed_shared_read_objects_can_receive_acl_handles() {
        let mut proofs = std::collections::HashSet::new();
        for code in 0..3_usize.pow(5) {
            let states = std::array::from_fn(|i| {
                [Missing, Private, SharedRead][code / 3_usize.pow(i as u32) % 3]
            });
            for directory in [None, Some(false), Some(true)] {
                let plan = Plan::new(directory, states);
                if states[1] == Missing && states[2..] != [Missing; 3] {
                    assert!(plan.is_none());
                    continue;
                }
                let plan = plan.unwrap();
                assert!(proofs.insert(plan.snapshot()));
                let expected: Vec<_> = PROFILE_FILES
                    .iter()
                    .copied()
                    .zip(states)
                    .filter_map(|(name, state)| (state == SharedRead).then_some(name))
                    .collect();
                let names = plan.changes();
                let root = usize::from(directory == Some(true));
                assert_eq!(names.first() == Some(&"."), root == 1);
                assert_eq!(names[root..], expected);
                for (index, name) in plan.file_changes() {
                    assert_eq!(PROFILE_FILES[index], name);
                    assert_eq!(states[index], SharedRead);
                }
            }
        }
        assert_eq!(proofs.len(), 3 * 3 * (1 + 2 * 27));
    }

    #[test]
    fn r1231_unchanged_guard_appearance_and_directory_scope_change_the_proof() {
        let old = [Missing, SharedRead, Missing, Missing, Missing];
        let reviewed = Plan::new(None, old).unwrap();
        assert_eq!(reviewed.changes(), ["orchestration.db"]);
        for i in [0, 2, 3, 4] {
            let mut now = old;
            now[i] = Private;
            let fresh = Plan::new(None, now).unwrap();
            assert_eq!(reviewed.changes(), fresh.changes());
            assert_ne!(reviewed.snapshot(), fresh.snapshot());
        }
        let with_root = Plan::new(Some(false), old).unwrap();
        assert_eq!(with_root.changes(), reviewed.changes());
        assert_ne!(with_root.snapshot(), reviewed.snapshot());
        assert_eq!(
            Plan::new(Some(true), [SharedRead; 5]).unwrap().changes(),
            [
                ".",
                "orchestration.writer.lock",
                "orchestration.db",
                "orchestration.db-wal",
                "orchestration.db-shm",
                "orchestration.db-journal",
            ]
        );
    }
}
