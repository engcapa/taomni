//! Only the original direct cleanup can issue a receipt for a completed
//! deletion prefix. Names, ordering and counts are fixed by the closed
//! journal. Live data alone is never accepted as prior authority.
use super::*;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TailReview {
    pub member: TailPrimary,
    pub cleared: usize,
    pub row: Review,
}

pub(super) struct Tail {
    pub(super) record: [u8; 32],
    pub(super) phase: StagePrefix,
    pub(super) member: TailPrimary,
}

pub(super) fn package_binding(
    commit: [u8; 32],
    record: [u8; 32],
    phase: StagePrefix,
    stage: [u8; 32],
) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"taomni.pending.authorized-cleanup.prefix.v1\0");
    digest.update(commit);
    digest.update(record);
    for group in [phase.removed, phase.remaining] {
        digest.update([group.len() as u8]);
        for name in group {
            digest.update(name.as_bytes());
            digest.update([0]);
        }
    }
    digest.update(stage);
    digest.finalize().into()
}

impl Tail {
    pub(super) fn bind(&self, commit: [u8; 32], original: [u8; 32], stage: [u8; 32]) -> [u8; 32] {
        package_binding(commit, original, self.phase, stage)
    }

    pub(super) fn append(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"taomni.pending.prefix.choice.v1\0");
        out.extend_from_slice(&self.record);
        out.push(self.phase.removed.len() as u8);
        out.push(self.phase.remaining.len() as u8);
        out.extend_from_slice(self.member.name().as_bytes());
        out.push(0);
    }
}

/// Review one explicitly named remaining primary. The caller supplies
/// three separate original records, including the actual completed prefix.
/// A complete-package approval can never be applied to a partial group.
pub fn review_tail(
    root: &Path,
    commit: [u8; 32],
    record: [u8; 32],
    tail: [u8; 32],
    cleared: usize,
    member: TailPrimary,
    selected: Option<&TailReview>,
    confirm: impl FnOnce(&TailReview, &[u8]) -> bool,
) -> io::Result<Option<TailReview>> {
    if !(1..=2).contains(&cleared)
        || [commit, record, tail].contains(&[0; 32])
        || commit == record
        || tail == record
        || tail == commit
    {
        return Err(unsafe_object());
    }
    if selected.is_some_and(|r| r.member != member || r.cleared != cleared) {
        return Ok(None);
    }
    let journal = Journal::open(root, Stage::Remaining(commit))?;
    let phase = StagePrefix::from_plan(&journal.plan, cleared).ok_or_else(unsafe_object)?;
    if !phase.allows(member) {
        return Err(unsafe_object());
    }
    let names = phase.remaining.to_vec();
    let volume = journal.base.volume;
    let package = match member {
        TailPrimary::Agent => Package::open(root, volume, names, false)?,
        TailPrimary::Sessions => Package::for_companion(root, volume, names, Companion::Sessions)?,
    };
    let live = Live {
        journal,
        package,
        commit,
        record,
        tail: Some(Tail {
            phase,
            record: tail,
            member,
        }),
    };
    let result = review_selected_primary(live, selected.map(|s| &s.row), |row, digest| {
        let choice = TailReview {
            member,
            cleared,
            row: row.clone(),
        };
        confirm(&choice, digest)
    })?;
    Ok(result.map(|row| TailReview {
        member,
        cleared,
        row,
    }))
}
