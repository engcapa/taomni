//! Scope a single DACL change to a saved Agent member while all active
//! participants still match the journal's original preimages. This proves
//! neither execution order nor historical ACLs. The owner verifies those
//! independently. No active file or control is ever selected for writing.
use super::{Journal, JournalReview, Path, Stage, io, unsafe_object, valid_id};

fn counts(files: usize, absent: usize) -> bool {
    if !(1..=12).contains(&files) || absent > 9 {
        return false;
    }
    let total = files + absent;
    matches!(total, 4 | 8 | 12) && files >= total / 4
}

pub fn review_uncommitted_agent_member(
    path: &Path,
    selected: Option<(&str, u32, usize, usize)>,
    confirm: impl FnOnce(&JournalReview, usize, usize, &[u8]) -> bool,
) -> io::Result<Option<(JournalReview, usize, usize)>> {
    if selected.is_some_and(|(id, n, files, absent)| {
        !valid_id(id) || n >= 12 || !counts(files, absent) || n as usize >= files + absent
    }) {
        return Err(unsafe_object());
    }
    let (journal, proof, review) = Journal::inspected(path, Stage::Uncommitted)?;
    let files = journal.plan.numbered.len();
    let absent = journal
        .plan
        .stage
        .len()
        .checked_mul(4)
        .and_then(|slots| slots.checked_sub(files))
        .ok_or_else(unsafe_object)?;
    if !counts(files, absent)
        || files != review.members.len() + review.guarded_files
        || journal.previous.is_some()
        || journal.progress.is_some()
        || journal.published_companions.is_some()
    {
        return Err(unsafe_object());
    }
    if !confirm(&review, files, absent, &proof) {
        return Ok(None);
    }
    let Some(target) = selected
        .filter(|(_, _, matched, missing)| (*matched, *missing) == (files, absent))
        .and_then(|(id, n, _, _)| review.find(id, n))
        .cloned()
    else {
        return Ok(None);
    };
    let fresh = journal.protect(&target, review, &proof)?;
    Ok(Some((fresh, files, absent)))
}
