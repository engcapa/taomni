//! Only the Agent family of the original previous and rolling copies
//! may be reviewed. The numbered, active and staging objects remain
//! read-only witnesses and have their own independent routes.
use super::*;
use crate::committed_journal::staged_copies::{closed_records, complete, protected};
use ordinal::Custody;

#[path = "windows_original_copies.rs"]
mod original;
pub use original::{BeforeRotation, OriginalPosition, review_original_copies};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiesReview {
    pub numbered: JournalReview,
    pub cleared: usize,
    pub remaining: Vec<Member>,
    pub copies: Vec<CopyMember>,
}

pub(super) fn files(journal: &Journal) -> io::Result<Vec<CopyMember>> {
    if journal.progress.is_none() {
        return original::files(journal);
    }
    let prior = journal.previous.as_ref().ok_or_else(unsafe_object)?;
    let chain = journal.progress.as_ref().ok_or_else(unsafe_object)?;
    let visible = if chain.remaining_old.is_empty() {
        &chain.published
    } else {
        &chain.remaining_old
    };
    let mut rows = Vec::new();
    for (family, directory, names) in [
        (CopyFamily::Previous, prior, &chain.moved),
        (CopyFamily::Rolling, &journal.rolling, visible),
    ] {
        for &name in names {
            let file = directory
                .entries
                .get(name)
                .and_then(Option::as_ref)
                .ok_or_else(unsafe_object)?;
            rows.push(CopyMember {
                family,
                name,
                bytes: size(&file.file)?,
                shared_read: file.proof.change,
            });
        }
    }
    let valid = if journal.published_companions.is_none() {
        let view = journal.review()?;
        journal.staging.is_some()
            && crate::committed_journal::staged_copies::rotation_matches(
                &rows,
                chain,
                view.members.len(),
                view.guarded_files,
            )
    } else {
        chain.remaining_old.is_empty()
            && chain.pending_publish.is_empty()
            && complete(&rows, &chain.moved, &chain.published)
    };
    if !valid {
        return Err(unsafe_object());
    }
    Ok(rows)
}

/// Raw evidence is for the current offline approval only. The callback
/// must bind the entire preview, profile, record sequence and selected
/// family. A failed postcondition requires another inspection.
pub fn review_pending_copies(
    path: &Path,
    commit: [u8; 32],
    stage: [u8; 32],
    cleared: usize,
    tail: Option<[u8; 32]>,
    selected: Option<&CopyMember>,
    confirm: impl FnOnce(&CopiesReview, &[u8]) -> bool,
) -> io::Result<Option<CopiesReview>> {
    let (journal, guard, layout) =
        Custody::pin(path, commit, stage, cleared, tail, Inspection::Copies)?;
    let stable = guard.evidence(&journal)?;
    protect(
        journal,
        cleared,
        stable,
        selected,
        confirm,
        |journal, stable| {
            guard.verify(journal, stable)?;
            guard.remaining(layout)
        },
    )
}

/// Only the exact interrupted move/publication prefix under both original
/// private records. The old suffix and new prefix have different authority.
/// Never advance the rotation or infer an unrecorded file.
pub fn review_rotating_copies(
    path: &Path,
    selected: Option<&CopyMember>,
    confirm: impl FnOnce(&CopiesReview, &RotationProgress, &[u8]) -> bool,
) -> io::Result<Option<(CopiesReview, RotationProgress)>> {
    let journal = Journal::pin(path, Stage::Partial, Inspection::Copies)?;
    let progress = journal.progress.clone().ok_or_else(unsafe_object)?;
    let mut stable = b"taomni.agent.rotating.copies.v1\0".to_vec();
    progress.bind(&mut stable);
    let result = protect(
        journal,
        0,
        stable,
        selected,
        |view, proof| confirm(view, &progress, proof),
        |current, _| {
            if current.staging.is_none()
                || current.published_companions.is_some()
                || current.progress.as_ref() != Some(&progress)
                || current.verify_bytes()?.is_some()
            {
                return Err(unsafe_object());
            }
            Ok(Vec::new())
        },
    )?;
    Ok(result.map(|view| (view, progress)))
}

/// Both original private control files, all numbered files, and the original
/// staging layout must still be present. Never substitute a detached digest
/// from the later cleanup phases. An incomplete rotation cannot enter here.
pub fn review_published_copies(
    path: &Path,
    selected: Option<&CopyMember>,
    confirm: impl FnOnce(&CopiesReview, usize, &[u8]) -> bool,
) -> io::Result<Option<(CopiesReview, usize)>> {
    let journal = Journal::pin(path, Stage::Published, Inspection::Copies)?;
    let progress = journal.progress.as_ref().ok_or_else(unsafe_object)?;
    let others = journal.published_companions.ok_or_else(unsafe_object)?;
    let review = journal.review()?;
    if !crate::committed_journal::staged_copies::publication_matches(
        &files(&journal)?,
        progress,
        review.members.len(),
        review.guarded_files,
        others,
    ) {
        return Err(unsafe_object());
    }
    let mut stable = b"taomni.agent.published.copies.v1\0".to_vec();
    progress.bind_publication(others, &mut stable);
    let result = protect(
        journal,
        0,
        stable,
        selected,
        |view, proof| confirm(view, others, proof),
        |current, _| {
            if current.staging.is_none()
                || current.published_companions != Some(others)
                || current.verify_bytes()?.is_some()
            {
                return Err(unsafe_object());
            }
            Ok(Vec::new())
        },
    )?;
    Ok(result.map(|view| (view, others)))
}

// Bind the former package through the exact original record, and keep a
// new purpose separate from the complete and partial package proofs.
pub(super) fn completion(commit: [u8; 32], stage: [u8; 32], files: usize) -> io::Result<[u8; 32]> {
    group::records(commit, stage, None)?;
    if !(1..=3).contains(&files) {
        return Err(unsafe_object());
    }
    let mut h = Sha256::new();
    h.update(b"taomni.agent.original.staging.absent.v1\0");
    h.update([files as u8]);
    h.update(commit);
    h.update(stage);
    Ok(h.finalize().into())
}

/// Only the exact post-cleanup site with all three independent records
/// can offer a family review. Never derive the missing record on restart.
pub fn review_closed_copies(
    path: &Path,
    commit: [u8; 32],
    stage: [u8; 32],
    completed: [u8; 32],
    selected: Option<&CopyMember>,
    confirm: impl FnOnce(&CopiesReview, &[u8]) -> bool,
) -> io::Result<Option<CopiesReview>> {
    group::records(commit, stage, Some(completed))?;
    let journal = Journal::pin(path, Stage::Closed(commit), Inspection::Copies)?;
    let files = pending_primaries(&journal.plan)
        .ok_or_else(unsafe_object)?
        .len();
    if !closed_records(files, commit, stage, completed) {
        return Err(unsafe_object());
    }
    let package = completion(commit, stage, files)?;
    let mut stable = b"taomni.agent.closed.copies.v1\0".to_vec();
    for digest in [commit, stage, completed] {
        stable.extend_from_slice(&digest);
    }
    protect(journal, files, stable, selected, confirm, |journal, _| {
        let mut left = LIMIT;
        if binding::verify_mode(journal, commit, package, &mut left)? != completed
            || journal.verify_budget(left)?.is_some()
        {
            return Err(unsafe_object());
        }
        Ok(Vec::new())
    })
}

fn protect(
    mut journal: Journal,
    cleared: usize,
    stable: Vec<u8>,
    selected: Option<&CopyMember>,
    confirm: impl FnOnce(&CopiesReview, &[u8]) -> bool,
    verify: impl Fn(&Journal, &[u8]) -> io::Result<Vec<Member>>,
) -> io::Result<Option<CopiesReview>> {
    let approved = journal.snapshot(None)?;
    let mut view = CopiesReview {
        numbered: journal.review()?,
        cleared,
        remaining: verify(&journal, &stable)?,
        copies: files(&journal)?,
    };
    if view.numbered.members.is_empty() || journal.snapshot(None)? != approved {
        return Err(unsafe_object());
    }
    let choice = match selected {
        Some(target) => {
            let Some(expected) = protected(&view.copies, *target) else {
                return Ok(None);
            };
            Some((*target, expected))
        }
        None => None,
    };
    let mut evidence = stable.clone();
    evidence.extend_from_slice(&approved);
    if !confirm(&view, &evidence) {
        return Ok(None);
    }
    let (target, expected) = choice.ok_or_else(unsafe_object)?;
    if verify(&journal, &stable)? != view.remaining || journal.snapshot(None)? != approved {
        return Err(unsafe_object());
    }
    let unchanged = journal.snapshot_for(None, Some(target))?;
    families::reopen(&mut journal, target)?;
    if verify(&journal, &stable)? != view.remaining
        || journal.snapshot(None)? != approved
        || files(&journal)? != view.copies
    {
        return Err(unsafe_object());
    }
    families::protect(&mut journal, target)?;
    if verify(&journal, &stable)? != view.remaining
        || journal.snapshot_for(None, Some(target))? != unchanged
        || files(&journal)? != expected
        || journal.review()? != view.numbered
    {
        return Err(unsafe_object());
    }
    view.copies = expected;
    Ok(Some(view))
}
