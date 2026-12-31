//! Match the observed files against one prefix of the direct restore loop.
//! Original journal ordinals are sorted by destination. Files are applied
//! in manifest order instead, followed by WAL, SHM and journal deletion.
//! No count here denotes permission to finish that restore.
use super::{MEMBERS, NOTES, Plan, SESSION};
use std::collections::{BTreeMap, BTreeSet};

/// Public fixed aliases only. Never include profile paths or file contents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplacementProgress {
    pub replaced: Vec<&'static str>,
    pub waiting: Vec<&'static str>,
    pub removed: Vec<&'static str>,
    pub retained: Vec<&'static str>,
    pub absent: Vec<&'static str>,
}

impl ReplacementProgress {
    pub fn families(&self) -> usize {
        self.replaced.len() + self.waiting.len()
    }

    pub(crate) fn bind(&self, proof: &mut Vec<u8>) {
        proof.extend_from_slice(b"taomni.profile-privacy.uncommitted-prefix.v1\0");
        for group in [
            &self.replaced,
            &self.waiting,
            &self.removed,
            &self.retained,
            &self.absent,
        ] {
            proof.extend_from_slice(&(group.len() as u64).to_le_bytes());
            for role in group {
                proof.extend_from_slice(role.as_bytes());
                proof.push(0);
            }
        }
    }
}

// Absence is a positively checked empty slot. A missing observation, failed
// read, sharing violation or indeterminate name must propagate as None.
#[derive(Clone, Debug)]
pub(crate) enum Observed {
    Absent,
    File { sha256: String, bytes: u64 },
}

pub(super) fn family(primary: &str) -> Option<([&'static str; 4], [&'static str; 4])> {
    if primary == MEMBERS[0] {
        Some((
            MEMBERS,
            ["agent", "agent:wal", "agent:shm", "agent:journal"],
        ))
    } else if primary == NOTES[0] {
        Some((NOTES, ["notes", "notes:wal", "notes:shm", "notes:journal"]))
    } else if primary == SESSION[0] {
        Some((
            SESSION,
            ["desktop", "desktop:wal", "desktop:shm", "desktop:journal"],
        ))
    } else {
        None
    }
}

impl Plan {
    pub(crate) fn replacement_progress(
        &self,
        mut observe: impl FnMut(&'static str) -> Option<Observed>,
    ) -> Option<ReplacementProgress> {
        if self.replacement_order.len() != self.stage.len()
            || !self.stage.contains_key(MEMBERS[0])
            || !(1..=3).contains(&self.stage.len())
        {
            return None;
        }
        let mut originals = self
            .numbered
            .values()
            .map(|saved| (saved.name, saved.sha256.as_str()))
            .collect::<BTreeMap<_, _>>();
        if originals.len() != self.numbered.len() {
            return None;
        }
        let mut progress = ReplacementProgress::default();
        let mut distinct = BTreeSet::new();
        // A retained original file ends the prefix. Originally absent
        // companions neither end the prefix nor count as completed work.
        let mut forward = true;
        for &primary in &self.replacement_order {
            let (names, roles) = family(primary)?;
            let (digest, size) = self.stage.get(primary)?;
            let before = originals.remove(primary)?;
            // All primary roles and versions must be distinguishable.
            if !distinct.insert(before) || !distinct.insert(digest.as_str()) {
                return None;
            }
            match observe(primary)? {
                Observed::File { sha256, bytes } if bytes > 0 && sha256 == before => {
                    progress.waiting.push(roles[0]);
                    forward = false;
                }
                Observed::File { sha256, bytes }
                    if forward
                        && bytes > 0
                        && bytes == *size
                        && sha256.as_str() == digest.as_str() =>
                {
                    progress.replaced.push(roles[0]);
                }
                _ => return None,
            }
            for index in 1..4 {
                let name = names[index];
                let role = roles[index];
                match (originals.remove(name), observe(name)?) {
                    (None, Observed::Absent) => progress.absent.push(role),
                    (Some(_), Observed::Absent) if forward => progress.removed.push(role),
                    (Some(expected), Observed::File { sha256, .. })
                        if expected == sha256.as_str() =>
                    {
                        progress.retained.push(role);
                        forward = false;
                    }
                    _ => return None,
                }
            }
        }
        if !originals.is_empty()
            || progress.replaced.is_empty()
            || progress.families() + progress.retained.len() + progress.removed.len()
                != self.numbered.len()
            || progress.absent.len() + self.numbered.len() != 4 * progress.families()
        {
            return None;
        }
        Some(progress)
    }
}

#[cfg(test)]
#[path = "replacement_progress_tests.rs"]
mod tests;
