//! Match the exact prefix of backup::restore::journal::agent_copies::finish.
//! Ordinals follow lexical destination order, while the actual moves start
//! with the primary and the copies end with the primary. Never sort by ID.
use super::{MEMBERS, NOTES, Plan, SESSION};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RotationProgress {
    pub moved: Vec<&'static str>,
    pub remaining_old: Vec<&'static str>,
    pub published: Vec<&'static str>,
    pub pending_publish: Vec<&'static str>,
}

impl RotationProgress {
    pub fn completed_steps(&self) -> usize {
        self.moved.len() + self.published.len()
    }

    pub fn total_steps(&self) -> usize {
        self.completed_steps() + self.remaining_old.len() + self.pending_publish.len()
    }

    pub(crate) fn bind_publication(&self, companions: usize, proof: &mut Vec<u8>) {
        proof.extend_from_slice(b"taomni.profile-privacy.complete-publication.v1\0");
        proof.extend_from_slice(&(companions as u64).to_le_bytes());
        for group in [&self.moved, &self.published] {
            proof.extend_from_slice(&(group.len() as u64).to_le_bytes());
            for role in group {
                proof.extend_from_slice(role.as_bytes());
                proof.push(0);
            }
        }
    }

    pub(crate) fn bind(&self, proof: &mut Vec<u8>) {
        proof.extend_from_slice(b"taomni.profile-privacy.partial-rotation.v1\0");
        for list in [
            &self.moved,
            &self.remaining_old,
            &self.published,
            &self.pending_publish,
        ] {
            for name in list {
                proof.extend_from_slice(name.as_bytes());
                proof.push(0);
            }
            proof.push(0);
        }
    }
}

impl Plan {
    // The parser already derives each role from its original destination.
    // Never infer a new member from a rolling filename or a matching hash.
    pub(crate) fn published_digest(&self, member: &str) -> Option<&str> {
        if !MEMBERS.contains(&member) {
            return None;
        }
        let mut matches = self.numbered.values().filter(|entry| entry.name == member);
        let value = matches.next()?;
        matches.next().is_none().then_some(value.sha256.as_str())
    }

    fn ordered_roles(&self) -> Option<(Vec<&'static str>, Vec<&'static str>)> {
        let old = MEMBERS
            .into_iter()
            .enumerate()
            .filter_map(|(n, name)| self.previous[n].as_ref().map(|_| name))
            .collect::<Vec<_>>();
        let new = MEMBERS
            .into_iter()
            .rev()
            .filter(|name| self.published_digest(name).is_some())
            .collect::<Vec<_>>();
        if old.first().is_some_and(|name| *name != MEMBERS[0])
            || new.last().copied() != Some(MEMBERS[0])
            || new.len()
                != self
                    .numbered
                    .values()
                    .filter(|v| MEMBERS.contains(&v.name))
                    .count()
        {
            return None;
        }

        Some((old, new))
    }

    // Every named object is checked again by digest on the pinned Windows
    // handles. A matching count alone never identifies an old or new role.
    pub(crate) fn published_rotation(
        &self,
        previous: [bool; 4],
        rolling: [bool; 4],
    ) -> Option<RotationProgress> {
        let (moved, published) = self.ordered_roles()?;
        if previous != MEMBERS.map(|name| moved.contains(&name))
            || rolling != MEMBERS.map(|name| published.contains(&name))
        {
            return None;
        }
        Some(RotationProgress {
            moved,
            remaining_old: vec![],
            published,
            pending_publish: vec![],
        })
    }

    // On the first startup path, journal.rs may copy additional non-Agent
    // rollback bytes only after the Agent primary has been published. The
    // recovery path can skip this loop entirely. Validate visible positions
    // in ORIGINAL ordinal order, without claiming their provenance or
    // granting any operation on another database.
    pub(crate) fn companion_prefix(&self, present: impl Fn(&str) -> bool) -> Option<usize> {
        let mut members = std::collections::BTreeSet::new();
        let mut count = 0;
        let mut gap = false;
        for saved in self
            .numbered
            .values()
            .filter(|v| !MEMBERS.contains(&v.name))
        {
            let name = saved.name;
            if !members.insert(name)
                || ![NOTES, SESSION]
                    .into_iter()
                    .any(|family| family.contains(&name) && self.stage.contains_key(family[0]))
            {
                return None;
            }
            if present(name) {
                if gap {
                    return None;
                }
                count += 1;
            } else {
                gap = true;
            }
        }
        for family in [NOTES, SESSION] {
            if self.stage.contains_key(family[0])
                && family
                    .into_iter()
                    .any(|n| present(n) && !members.contains(n))
            {
                return None;
            }
        }
        Some(count)
    }

    pub(crate) fn partial_rotation(
        &self,
        previous: [bool; 4],
        rolling: [bool; 4],
    ) -> Option<RotationProgress> {
        let (old, new) = self.ordered_roles()?;
        // An earlier edition may have retained a private empty folder.
        // Only the exact joint state of both families can prove progress.
        let retired = previous.into_iter().filter(|v| *v).count();
        if retired > old.len() {
            return None;
        }
        let (moved, remaining_old) = old.split_at(retired);
        if previous != MEMBERS.map(|name| moved.contains(&name)) {
            return None;
        }
        let copied = if remaining_old.is_empty() {
            rolling.into_iter().filter(|v| *v).count()
        } else {
            0
        };
        // The initial state has its own authorization. Once the new
        // primary is present there is no partial rotation to review.
        if retired + copied == 0 || copied >= new.len() {
            return None;
        }
        let (published, pending_publish) = new.split_at(copied);
        if rolling != MEMBERS.map(|name| remaining_old.contains(&name) || published.contains(&name))
        {
            return None;
        }
        Some(RotationProgress {
            moved: moved.to_vec(),
            remaining_old: remaining_old.to_vec(),
            published: published.to_vec(),
            pending_publish: pending_publish.to_vec(),
        })
    }
}

#[cfg(test)]
#[path = "rotation_progress_tests.rs"]
mod tests;
