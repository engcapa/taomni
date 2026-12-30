//! One original Agent ordinal only. An uncommitted forward-compatible
//! layout is not a request to apply, finish, undo or delete anything.
use super::{
    Journal, JournalReview, Path, ReplacementProgress, Stage, io, unsafe_object, valid_id,
};

pub fn review_replaced_agent_member(
    path: &Path,
    selected: Option<(&str, u32, usize, usize)>,
    confirm: impl FnOnce(&JournalReview, &ReplacementProgress, &[u8]) -> bool,
) -> io::Result<Option<(JournalReview, ReplacementProgress)>> {
    if selected.is_some_and(|(id, n, changed, removed)| {
        !valid_id(id) || n >= 12 || !(1..=3).contains(&changed) || removed > 3 * changed
    }) {
        return Err(unsafe_object());
    }
    let (journal, proof, review) = Journal::inspected(path, Stage::Replaced)?;
    let progress = journal.replacement.clone().ok_or_else(unsafe_object)?;
    if journal.previous.is_some()
        || journal.progress.is_some()
        || journal.published_companions.is_some()
        || progress.families() != journal.plan.stage.len()
        || progress.families() + progress.removed.len() + progress.retained.len()
            != review.members.len() + review.guarded_files
    {
        return Err(unsafe_object());
    }
    // Bind the exact ordered alias lists to this decision. The full
    // proof itself remains local. protect() re-verifies all original
    // bytes AND the same forward-compatible state before and after.
    let mut scoped = proof.clone();
    progress.bind(&mut scoped);
    if !confirm(&review, &progress, &scoped) {
        return Ok(None);
    }
    let Some(target) = selected
        .filter(|(_, _, changed, removed)| {
            (*changed, *removed) == (progress.replaced.len(), progress.removed.len())
        })
        .and_then(|(id, n, _, _)| review.find(id, n))
        .cloned()
    else {
        return Ok(None);
    };
    let fresh = journal.protect(&target, review, &proof)?;
    Ok(Some((fresh, progress)))
}
