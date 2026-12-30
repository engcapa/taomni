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

pub(super) struct Custody {
    staged: Package,
    commit: [u8; 32],
    original: [u8; 32],
    tail: Option<Tail>,
}

impl Custody {
    pub(super) fn pin(
        path: &Path,
        commit: [u8; 32],
        original: [u8; 32],
        cleared: usize,
        tail: Option<[u8; 32]>,
        mode: Inspection,
    ) -> io::Result<(Journal, Self, Layout)> {
        if !matches!(mode, Inspection::Ordinals | Inspection::Copies) {
            return Err(unsafe_object());
        }
        group::records(commit, original, tail)?;
        if (cleared > 0) != tail.is_some() || cleared > 2 {
            return Err(unsafe_object());
        }
        let journal = Journal::pin(path, Stage::Remaining(commit), mode)?;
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
        Ok((journal, guard, layout))
    }

    pub(super) fn remaining(&self, layout: Layout) -> io::Result<Vec<Member>> {
        let rows = self.staged.group_rows(layout)?;
        layout.inspect(&rows).ok_or_else(unsafe_object)?;
        Ok(rows)
    }

    pub(super) fn evidence(&self, journal: &Journal) -> io::Result<Vec<u8>> {
        let base = &journal.base;
        let mut out = match journal.mode {
            Inspection::Ordinals => Vec::from(b"taomni.pending.numbered.v1\0"),
            Inspection::Copies => Vec::from(b"taomni.pending.copies.v1\0"),
            _ => return Err(unsafe_object()),
        };
        out.extend_from_slice(&self.commit);
        out.extend_from_slice(&self.original);
        if let Some(tail) = &self.tail {
            tail.append(&mut out);
        }
        self.staged
            .snapshot(&base.owner, base.volume, false, &mut out)?;
        Ok(out)
    }

    pub(super) fn verify(&self, journal: &Journal, stable: &[u8]) -> io::Result<()> {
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
        if binding::verify_mode(journal, self.commit, stage, &mut left)? != authority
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
    let (mut journal, guard, layout) =
        Custody::pin(path, commit, original, cleared, tail, Inspection::Ordinals)?;
    let stable = guard.evidence(&journal)?;
    let approved = journal.snapshot(None)?;
    guard.verify(&journal, &stable)?;
    let remaining = guard.remaining(layout)?;
    let numbered = journal.review()?;
    if numbered.members.is_empty() || journal.snapshot(None)? != approved {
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
