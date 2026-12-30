//! Only the Agent family of the original previous and rolling copies
//! may be reviewed. The numbered, active and staging objects remain
//! read-only witnesses and have their own independent routes.
use super::*;
use crate::committed_journal::staged_copies::{complete, protected};
use ordinal::Custody;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiesReview {
    pub numbered: JournalReview,
    pub cleared: usize,
    pub remaining: Vec<Member>,
    pub copies: Vec<CopyMember>,
}

fn files(journal: &Journal) -> io::Result<Vec<CopyMember>> {
    let prior = journal.previous.as_ref().ok_or_else(unsafe_object)?;
    let chain = journal.progress.as_ref().ok_or_else(unsafe_object)?;
    let mut rows = Vec::new();
    for (family, directory, names) in [
        (CopyFamily::Previous, prior, &chain.moved),
        (CopyFamily::Rolling, &journal.rolling, &chain.published),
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
    if !complete(&rows, &chain.moved, &chain.published) {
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
    let (mut journal, guard, layout) =
        Custody::pin(path, commit, stage, cleared, tail, Inspection::Copies)?;
    let stable = guard.evidence(&journal)?;
    let approved = journal.snapshot(None)?;
    guard.verify(&journal, &stable)?;
    let mut view = CopiesReview {
        numbered: journal.review()?,
        cleared,
        remaining: guard.remaining(layout)?,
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
    guard.verify(&journal, &stable)?;
    if journal.snapshot(None)? != approved {
        return Err(unsafe_object());
    }
    let unchanged = journal.snapshot_for(None, Some(target))?;
    families::reopen(&mut journal, target)?;
    guard.verify(&journal, &stable)?;
    if journal.snapshot(None)? != approved || files(&journal)? != view.copies {
        return Err(unsafe_object());
    }
    families::protect(&mut journal, target)?;
    guard.verify(&journal, &stable)?;
    if journal.snapshot_for(None, Some(target))? != unchanged
        || files(&journal)? != expected
        || journal.review()? != view.numbered
        || guard.remaining(layout)? != view.remaining
    {
        return Err(unsafe_object());
    }
    view.copies = expected;
    Ok(Some(view))
}
