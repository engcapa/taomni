//! Review all remaining primary descriptors when more than one is
//! read-shared. Older single-file scopes still demand private peers.
//! Every application is an independent choice of exactly one member.
use super::*;
use crate::committed_journal::staged_group::Layout;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupReview {
    pub member: Primary,
    pub row: Review,
    pub members: Vec<Member>,
    pub cleared: usize,
}

pub(super) fn records(commit: [u8; 32], stage: [u8; 32], tail: Option<[u8; 32]>) -> io::Result<()> {
    if commit == [0; 32]
        || stage == [0; 32]
        || commit == stage
        || tail.is_some_and(|v| v == commit || v == stage || v == [0; 32])
    {
        return Err(unsafe_object());
    }
    Ok(())
}

impl GroupReview {
    fn bind(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"taomni.pending.read-shared.selection.v1\0");
        out.extend_from_slice(self.member.name().as_bytes());
        out.push(0);
        out.push(self.cleared as u8);
        out.push(self.members.len() as u8);
        for m in &self.members {
            out.extend_from_slice(m.primary.name().as_bytes());
            out.push(0);
            out.push(u8::from(m.shared_read));
            out.extend_from_slice(&m.bytes.to_le_bytes());
        }
        out.extend_from_slice(bytes);
        out
    }
}

/// Supply both original independent proofs for an intact package. Supply
/// the original first cleanup-step proof as well if the Notes primary has
/// already been removed by that operation. No other partial layout works.
pub fn review_group(
    path: &Path,
    commit: [u8; 32],
    stage: [u8; 32],
    tail: Option<[u8; 32]>,
    member: Primary,
    selected: Option<&GroupReview>,
    confirm: impl FnOnce(&GroupReview, &[u8]) -> bool,
) -> io::Result<Option<GroupReview>> {
    records(commit, stage, tail)?;
    let journal = Journal::open(path, Stage::Remaining(commit))?;
    let primaries = pending_primaries(&journal.plan).ok_or_else(unsafe_object)?;
    let layout = Layout::select(&primaries, tail.is_some(), member).ok_or_else(unsafe_object)?;
    let step = match (layout.prefix, tail) {
        (None, None) => None,
        (Some(phase), Some(record)) => Some(Tail {
            phase,
            record,
            member: match member {
                Primary::Agent => TailPrimary::Agent,
                Primary::Sessions => TailPrimary::Sessions,
                Primary::Notes => return Err(unsafe_object()),
            },
        }),
        _ => return Err(unsafe_object()),
    };
    let package = Package::group(path, journal.base.volume, layout)?;
    let live = Live {
        journal,
        package,
        commit,
        record: stage,
        tail: step,
    };
    let proof = live.snapshot(false)?;
    live.verify()?;
    let members = live.package.group_rows(layout)?;
    let target = layout.inspect(&members).ok_or_else(unsafe_object)?;
    let row = live.row()?;
    if row.change != target.shared_read
        || row.bytes != target.bytes
        || row.staged_files != primaries.len()
        || live.snapshot(false)? != proof
    {
        return Err(unsafe_object());
    }
    let view = GroupReview {
        member,
        row,
        members,
        cleared: usize::from(tail.is_some()),
    };
    if selected.is_some_and(|choice| choice != &view || !choice.row.change) {
        return Ok(None);
    }
    if !confirm(&view, &view.bind(&proof)) {
        return Ok(None);
    }
    if selected.is_none() {
        return Err(unsafe_object());
    }
    let members = layout.result(&view.members).ok_or_else(unsafe_object)?;
    // Live::protect rechecks the approved snapshot before acquiring
    // WRITE_DAC, after reopening and after the owner-only DACL is read
    // back. The postcondition ignores only the chosen descriptor.
    let row = live.protect(view.row, &proof)?;
    if row.change
        || layout
            .inspect(&members)
            .is_none_or(|m| m.shared_read || m.bytes != row.bytes)
    {
        return Err(unsafe_object());
    }
    Ok(Some(GroupReview {
        row,
        members,
        ..view
    }))
}
