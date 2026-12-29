//! A retired rolling family lives under one canonical restore UUID.
//! The numbered rollback copies next to it have no Agent ownership map
//! after journal cleanup. They are never part of this selection.
use crate::safety_copy::{MEMBERS, State};
use std::collections::BTreeSet;

pub(crate) const MAX_CANDIDATES: usize = 512;
pub(crate) const MAX_ENTRIES: usize = 16_384;

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, byte)| match i {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
            _ => byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase(),
        })
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Names {
    count: usize,
    pub ids: BTreeSet<String>,
    pub invalid: usize,
}

impl Names {
    pub(crate) fn collect(&mut self, name: Option<&str>) -> Option<()> {
        self.count = self.count.checked_add(1)?;
        if self.count > MAX_ENTRIES {
            return None;
        }
        let Some(name) = name else { return Some(()) };
        if !name
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("restore-"))
        {
            return Some(());
        }
        if let Some(id) = name.strip_prefix("restore-").filter(|id| valid_id(id)) {
            if !self.ids.insert(id.to_owned()) {
                return None;
            }
        } else {
            self.invalid += 1;
        }
        (self.ids.len() + self.invalid <= MAX_CANDIDATES).then_some(())
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct PreviousCopies {
    pub copies: Vec<PreviousCopy>,
    pub blocked: usize,
    pub empty: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousCopy {
    pub id: String,
    pub database_bytes: u64,
    pub files: Vec<&'static str>,
    pub change_files: Vec<&'static str>,
    pub change_directory: bool,
    pub outer_read_shared: bool,
}

impl PreviousCopy {
    pub fn changes(&self) -> bool {
        self.change_directory || !self.change_files.is_empty()
    }
}

pub(crate) enum Selection {
    Empty,
    Present(PreviousCopy),
}

pub(crate) struct Family {
    pub backups: State,
    pub restore: State,
    pub previous: State,
    pub files: [State; 4],
    pub bytes: u64,
}

impl Family {
    pub(crate) fn prepare(self, id: &str) -> Option<Selection> {
        if !valid_id(id)
            || !self.backups.present()
            || !self.restore.present()
            || !self.previous.present()
        {
            return None;
        }
        // The first rotation can create an empty previous-agent folder.
        // Orphan sidecars never form an eligible family.
        if !self.files[0].present() {
            return (self.files.iter().all(|s| !s.present()) && self.bytes == 0)
                .then_some(Selection::Empty);
        }
        if self.bytes == 0 {
            return None;
        }
        let mut plan = PreviousCopy {
            id: id.to_owned(),
            database_bytes: self.bytes,
            files: vec![],
            change_files: vec![],
            change_directory: self.previous == State::SharedRead,
            outer_read_shared: [self.backups, self.restore].contains(&State::SharedRead),
        };
        for (name, state) in MEMBERS.into_iter().zip(self.files) {
            if state.present() {
                plan.files.push(name);
            }
            if state == State::SharedRead {
                plan.change_files.push(name);
            }
        }
        Some(Selection::Present(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_copy::State::*;

    const ID: &str = "8a8360c7-9aaf-4d5e-9b52-146aab79fa1d";

    #[test]
    fn r516_canonical_uuid_is_the_only_historical_target() {
        assert!(valid_id(ID));
        for bad in [
            ID.to_ascii_uppercase(),
            ID.replace("-4d5e-", "-1d5e-"),
            ID.replace("-9b52-", "-7b52-"),
            ID.replace("-", ""),
            ID.replace("-", "_"),
            format!("{{{ID}}}"),
            format!("restore-{ID}"),
            format!("../{ID}"),
            format!("{ID}\\previous-agent"),
            format!("{ID}."),
            format!("{ID}:file"),
            format!("{ID} "),
            String::new(),
        ] {
            assert!(!valid_id(&bad), "{bad}");
        }
        let mut names = Names::default();
        for file in [
            "random.taobak",
            "pre_restore_safety_copy",
            "restore-journal",
            "RESTORE-8a8360c7-9aaf-4d5e-9b52-146aab79fa1d",
        ] {
            names.collect(Some(file)).unwrap()
        }
        names.collect(Some(&format!("restore-{ID}"))).unwrap();
        assert_eq!(names.invalid, 2);
        assert_eq!(names.ids.len(), 1);
        assert!(names.collect(Some(&format!("restore-{ID}"))).is_none());
    }

    #[test]
    fn r516_history_has_an_exact_order_and_hard_bounds_without_partial_success() {
        let mut names = Names::default();
        for n in (0..MAX_CANDIDATES).rev() {
            names
                .collect(Some(&format!(
                    "restore-{n:08x}-0000-4000-8000-000000000000"
                )))
                .unwrap();
        }
        assert_eq!(
            names.ids.first().unwrap(),
            "00000000-0000-4000-8000-000000000000"
        );
        assert!(names.collect(Some(&format!("restore-{ID}"))).is_none());
        let mut plain = Names::default();
        for _ in 0..MAX_ENTRIES {
            plain.collect(Some("other.taobak")).unwrap();
        }
        assert!(plain.collect(None).is_none());
    }

    fn family() -> Family {
        Family {
            backups: Private,
            restore: Private,
            previous: SharedRead,
            files: [SharedRead, Missing, Private, Missing],
            bytes: 4096,
        }
    }

    #[test]
    fn r516_unowned_parent_missing_primary_and_orphan_sidecars_are_ineligible() {
        for index in 0..3 {
            let mut f = family();
            f.files = [Missing; 4];
            f.files[1 + index] = Private;
            f.bytes = 0;
            assert!(f.prepare(ID).is_none());
        }
        for f in [
            Family {
                backups: Missing,
                ..family()
            },
            Family {
                restore: Missing,
                ..family()
            },
            Family {
                previous: Missing,
                ..family()
            },
            Family {
                bytes: 0,
                ..family()
            },
        ] {
            assert!(f.prepare(ID).is_none());
        }
        assert!(family().prepare("../rolling").is_none());
        let empty = Family {
            files: [Missing; 4],
            bytes: 0,
            ..family()
        };
        assert!(matches!(empty.prepare(ID), Some(Selection::Empty)));
    }

    #[test]
    fn r516_only_the_owned_directory_and_still_shared_members_are_selected() {
        for bits in 0..32 {
            let state = |i| {
                if bits & (1 << i) != 0 {
                    SharedRead
                } else {
                    Private
                }
            };
            let f = Family {
                files: std::array::from_fn(state),
                previous: state(4),
                restore: SharedRead,
                ..family()
            };
            let Some(Selection::Present(plan)) = f.prepare(ID) else {
                panic!("missing selection")
            };
            assert_eq!(plan.changes(), bits != 0);
            assert_eq!(plan.files, MEMBERS);
            assert!(plan.outer_read_shared);
            assert_eq!(plan.change_directory, state(4) == SharedRead);
            for (i, name) in MEMBERS.iter().enumerate() {
                assert_eq!(plan.change_files.contains(name), state(i) == SharedRead);
            }
        }
        let Some(Selection::Present(plan)) = family().prepare(ID) else {
            panic!("incomplete")
        };
        assert_eq!(plan.files, [MEMBERS[0], MEMBERS[2]]);
        assert_eq!(plan.change_files, [MEMBERS[0]]);
    }
}
