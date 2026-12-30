//! One complete, direct committed restore after removal of the original
//! instruction but before removing any staging member. No ordinal, undo,
//! publication, cleanup or database operation can be selected here.
use super::*;
use crate::committed_journal::pending_primaries;

#[path = "windows_pending_binding.rs"]
mod binding;
#[path = "windows_pending_package.rs"]
mod package;
use binding::site;
pub use binding::{Prepared, prepare};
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

struct Live {
    journal: Journal,
    package: Package,
    commit: [u8; 32],
    record: [u8; 32],
}

impl Live {
    fn open(path: &Path, commit: [u8; 32], record: [u8; 32]) -> io::Result<Self> {
        if commit == [0; 32] || record == [0; 32] || commit == record {
            return Err(unsafe_object());
        }
        let journal = Journal::open(path, Stage::Remaining(commit))?;
        let names = pending_primaries(&journal.plan).ok_or_else(unsafe_object)?;
        let package = Package::open(path, journal.base.volume, names, false)?;
        Ok(Self {
            journal,
            package,
            commit,
            record,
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
        if binding::verify(&self.journal, self.commit, stage, &mut left)? != self.record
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
    let live = Live::open(root, commit, record)?;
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
