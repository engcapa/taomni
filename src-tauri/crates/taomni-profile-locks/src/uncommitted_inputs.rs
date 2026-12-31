//! The private journal and the still-present direct intent are the only
//! source of roles. The UI cannot supply paths, hashes or an ordering.
use super::{
    JournalReview, LIMIT, MEMBERS, Plan,
    replacement::{ReplacementProgress, family},
    staged_copies::{CopyMember, original_matches},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputPhase {
    Unchanged,
    Replacing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputSource {
    Active,
    Staged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputMember {
    pub source: InputSource,
    pub name: &'static str,
    pub bytes: u64,
    pub shared_read: bool,
}

/// A prior family is identified by all four journal positions, even
/// when the primary was absent. Never infer the original state from disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prior {
    Saved,
    Empty,
}

pub(crate) fn prior_layout(original: [bool; 4], current: [bool; 4]) -> Option<Prior> {
    if original != current {
        None
    } else if original[0] {
        Some(Prior::Saved)
    } else if original == [false; 4] {
        Some(Prior::Empty)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputReview {
    pub phase: InputPhase,
    pub staged_files: usize,
    pub inputs: Vec<InputMember>,
    pub numbered: JournalReview,
    pub rolling: Vec<CopyMember>,
    pub replacement: Option<ReplacementProgress>,
}

// The active and saved hashes are independently verified on the real
// handles. Reconcile their classifications without guessing which of two
// identical versions was applied. An original sidecar that remains in
// place closes the forward prefix even within a single database family.
fn matches_history(plan: &Plan, observed: Option<&ReplacementProgress>) -> bool {
    let mut distinct = BTreeSet::new();
    let mut accounted = BTreeSet::new();
    if plan.replacement_order.len() != plan.stage.len() || !plan.stage.contains_key(MEMBERS[0]) {
        return false;
    }
    let mut forward = observed.is_some();
    let mut expected = ReplacementProgress::default();
    for &name in &plan.replacement_order {
        let Some((staged, bytes)) = plan.stage.get(name) else {
            return false;
        };
        let Some((names, roles)) = family(name) else {
            return false;
        };
        let Some(old) = plan.numbered.values().find(|row| row.name == name) else {
            return false;
        };
        if *bytes == 0
            || *bytes > LIMIT
            || !distinct.insert(&old.sha256)
            || !distinct.insert(staged)
            || !accounted.insert(name)
        {
            return false;
        }
        if forward && observed.is_some_and(|p| p.replaced.contains(&roles[0])) {
            expected.replaced.push(roles[0]);
        } else {
            forward = false;
            expected.waiting.push(roles[0]);
        }
        for i in 1..4 {
            let visible = plan.numbered.values().any(|row| row.name == names[i]);
            if !visible {
                expected.absent.push(roles[i]);
                continue;
            }
            if !accounted.insert(names[i]) {
                return false;
            }
            if forward && observed.is_some_and(|p| p.removed.contains(&roles[i])) {
                expected.removed.push(roles[i]);
            } else {
                forward = false;
                expected.retained.push(roles[i]);
            }
        }
    }
    accounted.len() == plan.numbered.len()
        && observed.is_none_or(|p| !p.replaced.is_empty() && *p == expected)
}

impl InputReview {
    pub(crate) fn consistent(&self, plan: &Plan) -> bool {
        self.consistent_for(plan, Prior::Saved)
    }
    pub(crate) fn consistent_empty(&self, plan: &Plan) -> bool {
        self.consistent_for(plan, Prior::Empty)
    }

    fn consistent_for(&self, plan: &Plan, prior: Prior) -> bool {
        let numbered = &self.numbered;
        let previous = plan.previous.each_ref().map(Option::is_some);
        let saved_shape = match prior {
            Prior::Saved => original_matches(
                &self.rolling,
                previous,
                numbered.members.len(),
                numbered.guarded_files,
                self.staged_files,
            ),
            Prior::Empty => {
                prior_layout(previous, [false; 4]) == Some(Prior::Empty)
                    && self.rolling.is_empty()
                    && (1..=MEMBERS.len()).contains(&numbered.members.len())
                    && (1..=3).contains(&self.staged_files)
                    && (self.staged_files - 1..=4 * (self.staged_files - 1))
                        .contains(&numbered.guarded_files)
            }
        };
        if self.staged_files != plan.stage.len()
            || self.phase == InputPhase::Replacing && self.replacement.is_none()
            || self.phase == InputPhase::Unchanged && self.replacement.is_some()
            || self.numbered.id != plan.id
            || !saved_shape
            || numbered.members.len() + numbered.guarded_files != plan.numbered.len()
            || !numbered.members.iter().map(|r| (r.ordinal, r.name)).eq(plan
                .numbered
                .iter()
                .filter(|(_, s)| MEMBERS.contains(&s.name))
                .map(|(n, s)| (*n, s.name)))
            || !matches_history(plan, self.replacement.as_ref())
        {
            return false;
        }
        let staged_bytes = plan.stage[MEMBERS[0]].1;
        let mut rows = self.inputs.iter();
        let Some((_, roles)) = family(MEMBERS[0]) else {
            return false;
        };
        for (name, role) in MEMBERS.into_iter().zip(roles) {
            let Some(original) = numbered.members.iter().find(|r| r.name == name) else {
                continue;
            };
            let replacement = self.replacement.as_ref();
            if replacement.is_some_and(|p| p.removed.contains(&role)) {
                continue;
            }
            let bytes = if replacement.is_some_and(|p| p.replaced.contains(&role)) {
                staged_bytes
            } else {
                original.bytes
            };
            if original.bytes > LIMIT
                || (name == MEMBERS[0] && original.bytes == 0)
                || !rows.next().is_some_and(|r| {
                    r.source == InputSource::Active && r.name == name && r.bytes == bytes
                })
            {
                return false;
            }
        }
        staged_bytes <= LIMIT
            && rows.next().is_some_and(|r| {
                r.source == InputSource::Staged && r.name == MEMBERS[0] && r.bytes == staged_bytes
            })
            && rows.next().is_none()
    }

    pub(crate) fn expected(&self, target: InputMember) -> Option<Self> {
        let mut result = self.clone();
        let mut matches = result
            .inputs
            .iter_mut()
            .filter(|r| r.name == target.name && r.source == target.source);
        let row = matches.next()?;
        if !target.shared_read
            || *row != target
            || matches.next().is_some()
            || !MEMBERS.contains(&target.name)
            || target.source == InputSource::Staged && target.name != MEMBERS[0]
        {
            return None;
        }
        row.shared_read = false;
        Some(result)
    }

    pub(crate) fn evidence(&self, pinned: &[u8]) -> Vec<u8> {
        let mut proof = if self.rolling.is_empty() {
            b"taomni.agent.empty-rolling-inputs.v1\0".to_vec()
        } else {
            b"taomni.agent.uncommitted-inputs.v1\0".to_vec()
        };
        proof.push(match self.phase {
            InputPhase::Unchanged => 1,
            InputPhase::Replacing => 2,
        });
        proof.extend_from_slice(self.numbered.id.as_bytes());
        proof.push(0);
        for count in [
            self.staged_files,
            self.inputs.len(),
            self.numbered.members.len(),
            self.numbered.guarded_files,
            self.rolling.len(),
        ] {
            proof.extend_from_slice(&(count as u64).to_le_bytes());
        }
        if let Some(progress) = &self.replacement {
            progress.bind(&mut proof);
        }
        for input in &self.inputs {
            proof.push(match input.source {
                InputSource::Active => 1,
                InputSource::Staged => 2,
            });
            proof.extend_from_slice(input.name.as_bytes());
            proof.push(0);
            proof.extend_from_slice(&input.bytes.to_le_bytes());
            proof.push(u8::from(input.shared_read));
        }
        proof.extend_from_slice(pinned);
        proof
    }
}

#[cfg(test)]
#[path = "uncommitted_input_tests.rs"]
mod tests;
