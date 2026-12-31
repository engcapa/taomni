//! Protection of the unrotated rolling family needs a different decision
//! from protection of a saved ordinal or a partly moved family.
use super::*;
use crate::committed_journal::staged_copies::original_matches;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeforeRotation {
    Unchanged,
    Replacing,
    Committed,
}

impl BeforeRotation {
    fn phase(self) -> Stage {
        match self {
            Self::Unchanged => Stage::Uncommitted,
            Self::Replacing => Stage::Replaced,
            Self::Committed => Stage::Original,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OriginalPosition {
    pub phase: BeforeRotation,
    pub staged_files: usize,
    pub previous_directory: bool,
    pub replacement: Option<ReplacementProgress>,
}

impl OriginalPosition {
    fn read(journal: &Journal, phase: BeforeRotation) -> io::Result<Self> {
        let staged_files = journal.plan.stage.len();
        let previous_directory = journal.previous.is_some();
        if journal.mode != Inspection::Copies
            || journal.staging.is_none()
            || journal.progress.is_some()
            || journal.published_companions.is_some()
            || (phase != BeforeRotation::Committed && previous_directory)
        {
            return Err(unsafe_object());
        }
        let replacement = journal.verify_bytes()?;
        match &replacement {
            Some(p)
                if phase == BeforeRotation::Replacing
                    && !p.replaced.is_empty()
                    && p.families() == staged_files
                    && p.families() + p.removed.len() + p.retained.len()
                        == journal.plan.numbered.len()
                    && p.removed.len() + p.retained.len() + p.absent.len() == 3 * staged_files => {}
            None if phase != BeforeRotation::Replacing => {}
            _ => return Err(unsafe_object()),
        }
        Ok(Self {
            phase,
            staged_files,
            previous_directory,
            replacement,
        })
    }

    fn evidence(&self) -> Vec<u8> {
        let mut proof = b"taomni.agent.unrotated.copies.v1\0".to_vec();
        proof.push(match self.phase {
            BeforeRotation::Unchanged => 1,
            BeforeRotation::Replacing => 2,
            BeforeRotation::Committed => 3,
        });
        proof.push(self.staged_files as u8);
        proof.push(u8::from(self.previous_directory));
        if let Some(p) = &self.replacement {
            p.bind(&mut proof);
        }
        proof
    }
}

pub(super) fn files(journal: &Journal) -> io::Result<Vec<CopyMember>> {
    let mut rows = Vec::new();
    for name in MEMBERS {
        let file = journal
            .rolling
            .entries
            .get(name)
            .ok_or_else(unsafe_object)?;
        if let Some(file) = file {
            rows.push(CopyMember {
                family: CopyFamily::Rolling,
                name,
                bytes: size(&file.file)?,
                shared_read: file.proof.change,
            });
        }
    }
    let review = journal.review()?;
    if !original_matches(
        &rows,
        journal.plan.previous.each_ref().map(Option::is_some),
        review.members.len(),
        review.guarded_files,
        journal.plan.stage.len(),
    ) {
        return Err(unsafe_object());
    }
    Ok(rows)
}

/// No automatic phase selection. Require both original records and all
/// active, staged and numbered witnesses. The original journal binds the
/// previous primary and each present sidecar by name and content.
pub fn review_original_copies(
    path: &Path,
    phase: BeforeRotation,
    selected: Option<&CopyMember>,
    confirm: impl FnOnce(&CopiesReview, &OriginalPosition, &[u8]) -> bool,
) -> io::Result<Option<(CopiesReview, OriginalPosition)>> {
    if selected.is_some_and(|row| row.family != CopyFamily::Rolling) {
        return Err(unsafe_object());
    }
    let journal = Journal::pin(path, phase.phase(), Inspection::Copies)?;
    let position = OriginalPosition::read(&journal, phase)?;
    let result = protect(
        journal,
        0,
        position.evidence(),
        selected,
        |view, proof| confirm(view, &position, proof),
        |current, _| {
            if OriginalPosition::read(current, phase)? != position {
                return Err(unsafe_object());
            }
            Ok(Vec::new())
        },
    )?;
    Ok(result.map(|view| (view, position)))
}
