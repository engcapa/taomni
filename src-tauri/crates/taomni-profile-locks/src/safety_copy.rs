//! The rolling safety copy is shared with other desktop stores. Only the
//! two named directories and these four Agent members can be tightened.
//! The live store, staged data and restore journal are always read-only.
pub(crate) const MEMBERS: [&str; 4] = [
    "orchestration.db",
    "orchestration.db-wal",
    "orchestration.db-shm",
    "orchestration.db-journal",
];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum State {
    #[default]
    Missing,
    Private,
    SharedRead,
}

impl State {
    pub(crate) fn present(self) -> bool {
        self != Self::Missing
    }
}

#[derive(Default)]
pub(crate) struct Inventory {
    pub(crate) desktop: [bool; 3],
    pub(crate) profile_use: bool,
    pub(crate) writer: bool,
    pub(crate) live: [bool; 4],
    pub(crate) journal: bool,
    pub(crate) intent: bool,
    pub(crate) staged: bool,
    pub(crate) backups: State,
    pub(crate) rolling: State,
    pub(crate) members: [State; 4],
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct SafetyCopyReview {
    pub live_database: bool,
    pub staged_intent: bool,
    pub backups_directory: bool,
    pub safety_directory: bool,
    pub change_backups_directory: bool,
    pub change_safety_directory: bool,
    pub files: Vec<&'static str>,
    pub change_files: Vec<&'static str>,
}

impl SafetyCopyReview {
    pub fn changes(&self) -> bool {
        self.change_backups_directory
            || self.change_safety_directory
            || !self.change_files.is_empty()
    }
}

impl Inventory {
    pub(crate) fn plan(self) -> Option<SafetyCopyReview> {
        if self.desktop.contains(&false)
            || !(self.profile_use || self.writer)
            || self.journal
            || self.staged != self.intent
            || (!self.live[0] && self.live[1..].contains(&true))
            || (!self.backups.present() && self.rolling.present())
            || (!self.rolling.present() && self.members.iter().any(|s| s.present()))
            || (!self.members[0].present() && self.members[1..].iter().any(|s| s.present()))
        {
            return None;
        }
        let mut review = SafetyCopyReview {
            live_database: self.live[0],
            staged_intent: self.intent,
            backups_directory: self.backups.present(),
            safety_directory: self.rolling.present(),
            change_backups_directory: self.backups == State::SharedRead,
            change_safety_directory: self.rolling == State::SharedRead,
            ..Default::default()
        };
        for (name, state) in MEMBERS.into_iter().zip(self.members) {
            if state.present() {
                review.files.push(name);
            }
            if state == State::SharedRead {
                review.change_files.push(name);
            }
        }
        Some(review)
    }
}

#[cfg(test)]
mod tests {
    use super::{Inventory, MEMBERS, State::*};

    fn source() -> Inventory {
        Inventory {
            desktop: [true; 3],
            profile_use: true,
            writer: true,
            live: [true, false, false, false],
            backups: SharedRead,
            rolling: SharedRead,
            members: [SharedRead, Private, Missing, SharedRead],
            ..Default::default()
        }
    }

    #[test]
    fn r391_fixed_agent_names_cover_only_the_rolling_copy() {
        let plan = source().plan().unwrap();
        assert!(plan.changes() && plan.live_database && !plan.staged_intent);
        assert!(plan.change_backups_directory && plan.change_safety_directory);
        assert_eq!(plan.files, [MEMBERS[0], MEMBERS[1], MEMBERS[3]]);
        assert_eq!(plan.change_files, [MEMBERS[0], MEMBERS[3]]);
        let old = Inventory {
            writer: false,
            live: [false; 4],
            intent: true,
            staged: true,
            ..source()
        }
        .plan()
        .unwrap();
        assert!(old.staged_intent && !old.live_database && old.changes());
        let private = Inventory {
            backups: Private,
            rolling: Private,
            members: [Private; 4],
            ..source()
        }
        .plan()
        .unwrap();
        assert!(!private.changes());
        assert_eq!(private.files, MEMBERS);
    }

    #[test]
    fn r391_handles_missing_destinations_without_creating_or_requiring_a_live_agent_store() {
        let old = || Inventory {
            backups: Missing,
            rolling: Missing,
            members: [Missing; 4],
            writer: false,
            live: [false; 4],
            ..source()
        };
        let empty = old().plan().unwrap();
        assert!(!empty.changes() && !empty.backups_directory && !empty.safety_directory);
        let parent = Inventory {
            backups: SharedRead,
            ..old()
        }
        .plan()
        .unwrap();
        assert!(
            parent.changes() && parent.change_backups_directory && !parent.change_safety_directory
        );
        let child = Inventory {
            backups: Private,
            rolling: SharedRead,
            ..old()
        }
        .plan()
        .unwrap();
        assert!(
            child.changes() && !child.change_backups_directory && child.change_safety_directory
        );
        assert!(child.files.is_empty());
    }

    #[test]
    fn r391_fails_closed_on_incomplete_profiles_journals_and_unpaired_restore_markers() {
        for bad in [
            Inventory {
                profile_use: false,
                writer: false,
                ..source()
            },
            Inventory {
                journal: true,
                ..source()
            },
            Inventory {
                staged: true,
                intent: true,
                journal: true,
                ..source()
            },
            Inventory {
                staged: true,
                ..source()
            },
            Inventory {
                intent: true,
                ..source()
            },
            Inventory {
                backups: Missing,
                ..source()
            },
            Inventory {
                rolling: Missing,
                ..source()
            },
        ] {
            assert!(bad.plan().is_none());
        }
        for i in 0..3 {
            let mut missing = source();
            missing.desktop[i] = false;
            assert!(missing.plan().is_none());
            let mut live = source();
            live.live = [false; 4];
            live.live[i + 1] = true;
            assert!(live.plan().is_none());
            let mut orphan = source();
            orphan.members = [Missing; 4];
            orphan.members[i + 1] = Private;
            assert!(orphan.plan().is_none());
        }
    }
}
