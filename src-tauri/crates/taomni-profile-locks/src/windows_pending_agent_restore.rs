//! The first copy review also admits a proven uncommitted preimage or forward
//! replacement prefix. All reviews before cleanup require the original
//! instruction. Later routes use independent witnesses after its removal.
//! The independent ordinal reader can tighten one numbered Agent file.
//! A separate reader protects a selected former or rolling Agent copy.
//! Other selections target one staged primary. No selection authorizes
//! rollback, publication, cleanup, or opening a database.
use super::*;
pub use crate::committed_journal::PendingCompanion as Companion;
pub use crate::committed_journal::TailPrimary;
use crate::committed_journal::{StagePrefix, pending_primaries};
#[path = "windows_pending_copies.rs"]
mod copies;
#[path = "windows_uncommitted_inputs.rs"]
mod inputs;
pub use crate::committed_journal::inputs::{InputMember, InputPhase, InputReview, InputSource};
pub use crate::committed_journal::retained::member::copy::{
    RetainedCopyError, RetainedMemberCopy, inspect_retained_copy_set, inspect_retained_linked_copy,
    inspect_retained_member_copy,
};
pub use crate::committed_journal::retained::member::{MemberRecordError, RetainedMemberRecord};
pub use crate::committed_journal::retained::{RecordError, RetainedRecord};
pub use crate::committed_journal::staged_copies::{CopyFamily, CopyMember};
pub use copies::{
    BeforeRotation, CopiesReview, OriginalPosition, review_closed_copies, review_original_copies,
    review_pending_copies, review_published_copies, review_rotating_copies,
};
pub use guards::unattributed::inspect_unattributed_numbers;
pub use inputs::{review_first_inputs, review_uncommitted_inputs};
#[path = "windows_rollback_inputs.rs"]
mod rollback;
pub use rollback::RollbackInputs;
#[path = "windows_restart_identity.rs"]
mod restart_source;
pub use restart_source::restart_identity;
#[path = "windows_pending_group.rs"]
mod group;
#[path = "windows_pending_ordinal.rs"]
mod ordinal;
#[path = "windows_pending_tail.rs"]
mod verified_tail;
pub use crate::committed_journal::staged_group::{Member, Primary};
pub use group::{GroupReview, review_group};
pub use ordinal::{OrdinalReview, review_pending_ordinals};
use verified_tail::Tail;
pub use verified_tail::{TailReview, review_tail};

#[path = "windows_pending_binding.rs"]
mod binding;
#[path = "windows_pending_package.rs"]
mod package;
use binding::site;
pub use binding::{Direct, Prepared, prepare};
use package::Package;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Review {
    pub id: String,
    pub bytes: u64,
    pub staged_files: usize,
    pub numbered_files: usize,
    pub previous_files: usize,
    pub change: bool,
}

/// A distinct selection type makes the original Agent review inadmissible
/// here, including when primary lengths and every count happen to match.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CompanionReview {
    pub companion: Companion,
    pub row: Review,
}

struct Live {
    journal: Journal,
    package: Package,
    commit: [u8; 32],
    record: [u8; 32],
    tail: Option<Tail>,
}

impl Live {
    fn open(
        path: &Path,
        commit: [u8; 32],
        record: [u8; 32],
        choice: Option<Companion>,
    ) -> io::Result<Self> {
        if commit == [0; 32] || record == [0; 32] || commit == record {
            return Err(unsafe_object());
        }
        let journal = Journal::open(path, Stage::Remaining(commit))?;
        let names = pending_primaries(&journal.plan).ok_or_else(unsafe_object)?;
        let package = match choice {
            None => Package::open(path, journal.base.volume, names, false)?,
            Some(member) => Package::for_companion(path, journal.base.volume, names, member)?,
        };
        Ok(Self {
            journal,
            package,
            commit,
            record,
            tail: None,
        })
    }

    fn row(&self) -> io::Result<Review> {
        let target = self.package.target()?;
        let plan = &self.journal.plan;
        let progress = self.journal.progress.as_ref().ok_or_else(unsafe_object)?;
        let guards = self
            .journal
            .published_companions
            .ok_or_else(unsafe_object)?;
        if progress.published.len() + guards != plan.numbered.len()
            || self.journal.entries.values().any(|f| f.proof.change)
        {
            return Err(unsafe_object());
        }
        Ok(Review {
            id: plan.id.clone(),
            bytes: size(&target.file)?,
            staged_files: pending_primaries(plan).ok_or_else(unsafe_object)?.len(),
            numbered_files: plan.numbered.len(),
            previous_files: progress.moved.len(),
            change: target.proof.change,
        })
    }

    fn snapshot(&self, skip_target_acl: bool) -> io::Result<Vec<u8>> {
        let mut bytes = self.journal.snapshot(None)?;
        bytes.extend_from_slice(&self.commit);
        bytes.extend_from_slice(&self.record);
        if let Some(tail) = &self.tail {
            tail.append(&mut bytes);
        }
        let base = &self.journal.base;
        self.package
            .snapshot(&base.owner, base.volume, skip_target_acl, &mut bytes)?;
        Ok(bytes)
    }

    fn verify(&self) -> io::Result<()> {
        let base = &self.journal.base;
        let mut left = LIMIT;
        let stage = self
            .package
            .identity(&base.owner, base.volume, None, &mut left)?;
        let (stage, authority) = match &self.tail {
            Some(tail) => (tail.bind(self.commit, self.record, stage), tail.record),
            None => (stage, self.record),
        };
        if binding::verify(&self.journal, self.commit, stage, &mut left)? != authority
            || self.journal.verify_budget(left)?.is_some()
        {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn protect(mut self, mut expected: Review, approved: &[u8]) -> io::Result<Review> {
        if !expected.change || self.row()? != expected || self.snapshot(false)? != approved {
            return Err(unsafe_object());
        }
        let stable = self.snapshot(true)?;
        self.package.upgrade(self.journal.base.volume)?;
        self.verify()?;
        let identity = &self.journal.base.owner.profile.pin.dir.identity;
        let descriptor = Descriptor::from_sddl(&identity.private_file_sddl())?;
        if self.snapshot(false)? != approved {
            return Err(unsafe_object());
        }
        let entry = self.package.subject.as_mut().ok_or_else(unsafe_object)?;
        entry
            .proof
            .protect(identity, &entry.file, false, &descriptor)?;
        expected.change = false;
        self.verify()?;
        if self.snapshot(true)? != stable || self.row()? != expected {
            return Err(unsafe_object());
        }
        Ok(expected)
    }
}

/// Both digests must come from independently verified original records.
/// The owner verifies historical access separately. The callback receives
/// local-only evidence for hashing, never for display or persistence.
pub fn review(
    root: &Path,
    commit: [u8; 32],
    record: [u8; 32],
    selected: Option<&Review>,
    confirm: impl FnOnce(&Review, &[u8]) -> bool,
) -> io::Result<Option<Review>> {
    review_selected_primary(Live::open(root, commit, record, None)?, selected, confirm)
}

/// Review exactly one selected staged primary from this original package.
/// Every other guard, including staged orchestration.db, must be private.
/// No caller can choose the active file or pass a path component here.
pub fn review_companion(
    root: &Path,
    commit: [u8; 32],
    record: [u8; 32],
    companion: Companion,
    selected: Option<&CompanionReview>,
    confirm: impl FnOnce(&CompanionReview, &[u8]) -> bool,
) -> io::Result<Option<CompanionReview>> {
    if selected.is_some_and(|choice| choice.companion != companion) {
        return Ok(None);
    }
    let live = Live::open(root, commit, record, Some(companion))?;
    let approved =
        review_selected_primary(live, selected.map(|choice| &choice.row), |row, proof| {
            let choice = CompanionReview {
                companion,
                row: row.clone(),
            };
            let mut bound = Vec::new();
            bound.extend_from_slice(b"taomni.pending.companion.selection.v1\0");
            bound.extend_from_slice(companion.name().as_bytes());
            bound.push(0);
            bound.extend_from_slice(proof);
            confirm(&choice, &bound)
        })?;
    Ok(approved.map(|row| CompanionReview { companion, row }))
}

fn review_selected_primary(
    live: Live,
    selected: Option<&Review>,
    confirm: impl FnOnce(&Review, &[u8]) -> bool,
) -> io::Result<Option<Review>> {
    let proof = live.snapshot(false)?;
    live.verify()?;
    let current = live.row()?;
    if live.snapshot(false)? != proof {
        return Err(unsafe_object());
    }
    if selected.is_some_and(|row| row != &current || !row.change) {
        return Ok(None);
    }
    if !confirm(&current, &proof) {
        return Ok(None);
    }
    if selected.is_none() || !current.change {
        return Err(unsafe_object());
    }
    live.protect(current, &proof).map(Some)
}

/// Read-only comparison after cleanup. No selection, confirmation callback,
/// approval token or writable handle is available to this route. A match
/// describes the surviving copies only, never the history of the live data.
pub fn inspect_retained_members(
    path: &Path,
    commit: [u8; 32],
    input: impl std::io::Read,
) -> io::Result<(JournalReview, RotationProgress, usize)> {
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    if !crate::committed_journal::retained::read_exact_record(input, &mut raw) {
        return Err(unsafe_object());
    }
    let journal = Journal::pin_source(
        path,
        Stage::Closed(commit),
        Inspection::Standard,
        Some(&raw),
    )?;
    let initial = journal.snapshot(None)?;
    journal.verify_bytes()?;
    let review = journal.review()?;
    let (progress, guarded) = publication(&journal, &review)?;
    if !journal.base.retained() || initial != journal.snapshot(None)? {
        return Err(unsafe_object());
    }
    Ok((review, progress, guarded))
}

/// Diagnose the separately retained stream even when the original profile
/// cannot be pinned. This entry point never accepts or opens a profile path.
pub fn inspect_retained_record(
    input: impl std::io::Read,
    commit: [u8; 32],
    generation: &str,
) -> Result<RetainedRecord, RecordError> {
    let (raw, observed) = retained_bytes(input)?;
    crate::committed_journal::retained::compare_record(&raw, commit, observed, generation)
}

/// Compare independent evidence for one declared Agent slot. The stream is
/// one ASCII SHA-256 line (LF), then the unmodified retained journal.
pub fn inspect_retained_member_record(
    mut input: impl std::io::Read,
    commit: [u8; 32],
    generation: &str,
    id: &str,
    ordinal: u32,
    name: &str,
) -> Result<RetainedMemberRecord, MemberRecordError> {
    use crate::committed_journal::retained::{member, verified_plan};
    let mut header = zeroize::Zeroizing::new([0u8; 65]);
    let evidence = member::read_digest(&mut input, &mut header)?;
    let (raw, observed) = retained_bytes(input).map_err(MemberRecordError::Record)?;
    let plan =
        verified_plan(&raw, commit, observed, generation).map_err(MemberRecordError::Record)?;
    member::compare(&plan, id, ordinal, name, evidence)
}

/// The original numbered primary was already missing. Match its known
/// digest against an independently published copy without authorizing
/// repair, restart, or any member mutation. Other omissions are fatal.
pub fn inspect_retained_published_primary(
    path: &Path,
    mut input: impl std::io::Read,
    commit: [u8; 32],
    generation: &str,
    id: &str,
    ordinal: u32,
) -> io::Result<RetainedMemberRecord> {
    use crate::committed_journal::retained::{member, verified_plan_at};
    let mut header = zeroize::Zeroizing::new([0u8; 65]);
    let evidence = member::read_digest(&mut input, &mut header).map_err(|_| unsafe_object())?;
    let (raw, observed) = retained_bytes(input).map_err(|_| unsafe_object())?;
    let plan = verified_plan_at(&raw, commit, observed, generation, Some(path))
        .map_err(|_| unsafe_object())?;
    let primary =
        member::compare(&plan, id, ordinal, MEMBERS[0], evidence).map_err(|_| unsafe_object())?;

    let journal = Journal::pin_source(
        path,
        Stage::Closed(commit),
        Inspection::PublishedPrimary(ordinal),
        Some(&raw),
    )?;
    let progress = journal.progress.as_ref().ok_or_else(unsafe_object)?;
    if journal.plan.id != primary.id
        || !journal.base.retained()
        || !progress.remaining_old.is_empty()
        || !progress.pending_publish.is_empty()
        || progress.completed_steps() != progress.total_steps()
        || progress.published.last().copied() != Some(MEMBERS[0])
        || journal.published_companions.is_none()
    {
        return Err(unsafe_object());
    }
    let snapshot = journal.snapshot(None)?;
    journal.verify_bytes()?;
    if snapshot != journal.snapshot(None)? {
        return Err(unsafe_object());
    }
    Ok(primary)
}

type JournalBytes = (zeroize::Zeroizing<Vec<u8>>, [u8; 32]);

fn retained_bytes(input: impl std::io::Read) -> Result<JournalBytes, RecordError> {
    use crate::committed_journal::retained::read_exact_record;
    use sha2::{Digest, Sha256};
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    if !read_exact_record(input, &mut raw) {
        return Err(RecordError::Stream);
    }
    let observed: [u8; 32] = Sha256::digest(raw.as_slice()).into();
    Ok((raw, observed))
}
