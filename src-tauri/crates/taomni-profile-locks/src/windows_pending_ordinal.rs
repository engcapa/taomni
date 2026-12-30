//! A committed direct restore may still have a complete staged set or
//! a witnessed cleanup prefix. Only one numbered Agent file may change.
//! The active, previous, rolling and staged files are pinned read-only.
use super::*;
use crate::committed_journal::staged_group::Layout;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrdinalReview {
    pub numbered: JournalReview,
    pub remaining: Vec<Member>,
    pub cleared: usize,
    pub previous_files: usize,
}

struct Custody {
    staged: Package,
    commit: [u8; 32],
    original: [u8; 32],
    tail: Option<Tail>,
}

impl Custody {
    fn evidence(&self, journal: &Journal) -> io::Result<Vec<u8>> {
        let base = &journal.base;
        let mut out = Vec::from(b"taomni.pending.numbered.v1\0");
        out.extend_from_slice(&self.commit);
        out.extend_from_slice(&self.original);
        if let Some(tail) = &self.tail {
            tail.append(&mut out);
        }
        self.staged
            .snapshot(&base.owner, base.volume, false, &mut out)?;
        Ok(out)
    }

    fn verify(&self, journal: &Journal, stable: &[u8]) -> io::Result<()> {
        let base = &journal.base;
        let mut left = LIMIT;
        let identity = self
            .staged
            .identity(&base.owner, base.volume, None, &mut left)?;
        let (stage, authority) = match &self.tail {
            Some(phase) => (
                phase.bind(self.commit, self.original, identity),
                phase.record,
            ),
            None => (identity, self.original),
        };
        if binding::verify_mode(journal, self.commit, stage, &mut left, true)? != authority
            || journal.verify_budget(left)?.is_some()
            || self.evidence(journal)? != stable
        {
            return Err(unsafe_object());
        }
        Ok(())
    }
}

/// A preview never acquires WRITE_DAC. Authorization must bind the
/// selected row, complete view and independent records to this evidence.
/// No path or file name provided by an operator is opened as an ordinal.
pub fn review_pending_ordinals(
    path: &Path,
    commit: [u8; 32],
    original: [u8; 32],
    cleared: usize,
    tail: Option<[u8; 32]>,
    selected: Option<&JournalMember>,
    confirm: impl FnOnce(&OrdinalReview, &[u8]) -> bool,
) -> io::Result<Option<OrdinalReview>> {
    group::records(commit, original, tail)?;
    if (cleared > 0) != tail.is_some() || cleared > 2 {
        return Err(unsafe_object());
    }
    let mut journal = Journal::pin(path, Stage::Remaining(commit), true)?;
    let names = pending_primaries(&journal.plan).ok_or_else(unsafe_object)?;
    let layout = Layout::custody(&names, cleared).ok_or_else(unsafe_object)?;
    let staged = Package::group(path, journal.base.volume, layout)?;
    let tail = match (layout.prefix, tail) {
        (None, None) => None,
        (Some(phase), Some(record)) => Some(Tail {
            phase,
            record,
            member: TailPrimary::Agent,
        }),
        _ => return Err(unsafe_object()),
    };
    let guard = Custody {
        staged,
        commit,
        original,
        tail,
    };
    let stable = guard.evidence(&journal)?;
    let approved = journal.snapshot(None)?;
    guard.verify(&journal, &stable)?;
    let remaining = guard.staged.group_rows(layout)?;
    let numbered = journal.review()?;
    if layout.inspect(&remaining).is_none()
        || numbered.members.is_empty()
        || journal.snapshot(None)? != approved
    {
        return Err(unsafe_object());
    }
    let mut view = OrdinalReview {
        numbered,
        remaining,
        cleared,
        previous_files: journal
            .progress
            .as_ref()
            .ok_or_else(unsafe_object)?
            .moved
            .len(),
    };
    if selected.is_some_and(|target| !target.change || !view.numbered.members.contains(target)) {
        return Ok(None);
    }
    let mut evidence = stable.clone();
    evidence.extend_from_slice(&approved);
    if !confirm(&view, &evidence) {
        return Ok(None);
    }
    let target = selected.ok_or_else(unsafe_object)?;
    view.numbered = journal.protect_checked(target, view.numbered, &approved, |pinned| {
        guard.verify(pinned, &stable)
    })?;
    if guard.staged.group_rows(layout)? != view.remaining {
        return Err(unsafe_object());
    }
    Ok(Some(view))
}
