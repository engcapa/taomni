//! Only the pre-commit snapshot and a verified direct replacement prefix
//! bind every witnessed active and staged role. Never use a committed record
//! to infer the state of the live profile.
use super::*;

impl InputPhase {
    fn stage(self) -> Stage {
        match self {
            Self::Unchanged => Stage::Uncommitted,
            Self::Replacing => Stage::Replaced,
        }
    }
}

fn view(journal: &Journal, phase: InputPhase) -> io::Result<InputReview> {
    if journal.mode != Inspection::Inputs
        || journal.previous.is_some()
        || journal.progress.is_some()
        || journal.published_companions.is_some()
    {
        return Err(unsafe_object());
    }
    let (_, staged) = journal.staging.as_ref().ok_or_else(unsafe_object)?;
    let mut inputs = Vec::new();
    for (source, entries, names) in [
        (InputSource::Active, &journal.base.controls, &MEMBERS[..]),
        (InputSource::Staged, &staged.entries, &MEMBERS[..1]),
    ] {
        for &name in names {
            if let Some(row) = entries.get(name).ok_or_else(unsafe_object)? {
                inputs.push(InputMember {
                    source,
                    name,
                    bytes: size(&row.file)?,
                    shared_read: row.proof.change,
                });
            }
        }
    }
    let result = InputReview {
        phase,
        staged_files: journal.plan.stage.len(),
        inputs,
        numbered: journal.review()?,
        rolling: copies::files(journal)?,
        replacement: journal.verify_bytes()?,
    };
    if !result.consistent(&journal.plan) {
        return Err(unsafe_object());
    }
    Ok(result)
}

/// The callback receives local, confidential evidence to hash. Do not
/// store or expose it. A preview or rejected decision opens no file for
/// modification. An error after consent requires new read-only inspection.
pub fn review_uncommitted_inputs(
    path: &Path,
    phase: InputPhase,
    selected: Option<&InputMember>,
    confirm: impl FnOnce(&InputReview, &[u8]) -> bool,
) -> io::Result<Option<InputReview>> {
    let mut journal = Journal::pin(path, phase.stage(), Inspection::Inputs)?;
    let before = journal.snapshot(None)?;
    let original = view(&journal, phase)?;
    if journal.snapshot(None)? != before {
        return Err(unsafe_object());
    }
    let decision = selected
        .map(|&row| {
            original
                .expected(row)
                .map(|expected| (row, expected))
                .ok_or_else(unsafe_object)
        })
        .transpose()?;
    if !confirm(&original, &original.evidence(&before)) {
        return Ok(None);
    }
    let Some((target, expected)) = decision else {
        return Ok(None);
    };
    if journal.snapshot(None)? != before {
        return Err(unsafe_object());
    }
    let witnesses = journal.snapshot_overlay(None, None, Some(target))?;
    input_guards::reopen(&mut journal, target)?;
    if journal.snapshot(None)? != before
        || view(&journal, phase)? != original
        || journal.snapshot(None)? != before
    {
        return Err(unsafe_object());
    }
    input_guards::protect(&mut journal, target)?;
    if journal.snapshot_overlay(None, None, Some(target))? != witnesses
        || view(&journal, phase)? != expected
        || journal.snapshot_overlay(None, None, Some(target))? != witnesses
    {
        return Err(unsafe_object());
    }
    Ok(Some(expected))
}
