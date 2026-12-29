//! Match the exact prefix of backup::restore::journal::agent_copies::finish.
//! Ordinals follow lexical destination order, while the actual moves start
//! with the primary and the copies end with the primary. Never sort by ID.
use super::{MEMBERS, Plan};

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

    pub(crate) fn partial_rotation(
        &self,
        previous: [bool; 4],
        rolling: [bool; 4],
    ) -> Option<RotationProgress> {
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
