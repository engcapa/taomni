//! Permission review is not permission to publish an intent. No pathname
//! or list of files from an archive is ever accepted by this policy.
use crate::safety_copy::State;

pub(crate) const DATABASE: &str = "orchestration.db";
pub(crate) const LIMIT: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StagedArchiveReview {
    pub live_database: bool,
    pub staged_intent: bool,
    pub change_staging_directory: bool,
    pub change_databases_directory: bool,
    pub change_files: Vec<&'static str>,
}

impl StagedArchiveReview {
    pub fn changes(&self) -> bool {
        self.change_staging_directory
            || self.change_databases_directory
            || !self.change_files.is_empty()
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Profile {
    pub desktop: [bool; 3],
    pub profile_use: bool,
    pub writer: bool,
    pub live: [bool; 4],
    pub journal: bool,
    pub intent: bool,
}

impl Profile {
    pub fn safe(self) -> bool {
        self.desktop.iter().all(|v| *v)
            && self.profile_use
            && !self.journal
            && if self.live[0] {
                self.writer
            } else {
                !self.live[1..].contains(&true)
            }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Staged {
    pub pending: State,
    pub databases: State,
    pub file: State,
    pub sidecars: [bool; 3],
    pub bytes: u64,
}

impl Staged {
    fn eligible(self) -> bool {
        self.pending.present()
            && self.databases.present()
            && self.file.present()
            && !self.sidecars.contains(&true)
            && self.bytes > 0
            && self.bytes <= LIMIT
    }

    /// Online diagnostics never create an offline approval. Archive
    /// identity and every byte still need validation after maintenance.
    pub(crate) fn needs_review(self, expected: u64) -> bool {
        self.eligible()
            && self.bytes == expected
            && [self.pending, self.databases, self.file].contains(&State::SharedRead)
    }

    pub(crate) fn plan(self, profile: Profile) -> Option<StagedArchiveReview> {
        if !profile.safe() || !self.eligible() {
            return None;
        }
        let mut report = StagedArchiveReview {
            live_database: profile.live[0],
            staged_intent: profile.intent,
            change_staging_directory: self.pending == State::SharedRead,
            change_databases_directory: self.databases == State::SharedRead,
            change_files: Vec::new(),
        };
        if self.file == State::SharedRead {
            report.change_files.push(DATABASE);
        }
        Some(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_copy::State::*;

    fn offline() -> Profile {
        Profile {
            desktop: [true; 3],
            profile_use: true,
            writer: true,
            live: [true, true, false, false],
            ..Default::default()
        }
    }
    fn shared() -> Staged {
        Staged {
            pending: SharedRead,
            databases: SharedRead,
            file: SharedRead,
            bytes: 4096,
            ..Default::default()
        }
    }

    #[test]
    fn r491_requires_the_complete_fixed_branch_and_an_exact_offline_profile() {
        let plan = shared().plan(offline()).unwrap();
        assert!(plan.changes() && plan.live_database && !plan.staged_intent);
        assert!(plan.change_staging_directory && plan.change_databases_directory);
        assert_eq!(plan.change_files, [DATABASE]);
        for i in 0..3 {
            let mut profile = offline();
            profile.desktop[i] = false;
            assert!(shared().plan(profile).is_none());
        }
        for profile in [
            Profile {
                profile_use: false,
                ..offline()
            },
            Profile {
                writer: false,
                ..offline()
            },
            Profile {
                journal: true,
                ..offline()
            },
            Profile {
                journal: true,
                intent: true,
                ..offline()
            },
            Profile {
                live: [false, false, true, false],
                ..offline()
            },
        ] {
            assert!(shared().plan(profile).is_none());
        }
        let older = Profile {
            live: [false; 4],
            writer: false,
            intent: true,
            ..offline()
        };
        let plan = shared().plan(older).unwrap();
        assert!(plan.staged_intent && !plan.live_database);
    }

    #[test]
    fn r491_inexact_size_absence_and_every_sidecar_suppress_staging_advice() {
        for staged in [
            Staged {
                pending: Missing,
                ..shared()
            },
            Staged {
                databases: Missing,
                ..shared()
            },
            Staged {
                file: Missing,
                ..shared()
            },
            Staged {
                bytes: 0,
                ..shared()
            },
            Staged {
                bytes: LIMIT + 1,
                ..shared()
            },
        ] {
            assert!(staged.plan(offline()).is_none());
            assert!(!staged.needs_review(staged.bytes));
        }
        for i in 0..3 {
            let mut staged = shared();
            staged.sidecars[i] = true;
            assert!(staged.plan(offline()).is_none());
            assert!(!staged.needs_review(4096));
        }
        assert!(shared().needs_review(4096));
        assert!(!shared().needs_review(4095));
    }

    #[test]
    fn r491_new_permission_review_covers_only_the_remaining_read_sharing() {
        for flags in 0..8 {
            let state = |n| if flags & n != 0 { SharedRead } else { Private };
            let staged = Staged {
                pending: state(1),
                databases: state(2),
                file: state(4),
                ..shared()
            };
            let plan = staged.plan(offline()).unwrap();
            assert_eq!(plan.changes(), flags != 0);
            assert_eq!(plan.change_staging_directory, flags & 1 != 0);
            assert_eq!(plan.change_databases_directory, flags & 2 != 0);
            assert_eq!(plan.change_files.contains(&DATABASE), flags & 4 != 0);
            assert_eq!(staged.needs_review(staged.bytes), flags != 0);
        }
    }
}
