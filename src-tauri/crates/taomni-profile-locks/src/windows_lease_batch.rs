//! Check every dispatch before selecting a bounded set to protect. Never
//! modify an object outside the selection or follow an inventory cursor.
use super::*;
use crate::lease_batches::{Batch, MAX_INVENTORY, append};
use std::ops::Range;

#[derive(Clone, Copy, Default)]
pub struct LeaseBatch {
    pub review: LeaseReview,
    pub total_workers: usize,
    pub selected_workers: usize,
    pub remaining_workers: usize,
    pub includes_lease_root: bool,
}

struct Slot {
    directory: Candidate,
    lease: Option<Candidate>,
}

impl Slot {
    fn open(path: &Path, id: &LogonIdentity, entry: &(String, bool)) -> io::Result<Self> {
        let (worker, present) = entry;
        let child = path.join(worker);
        let directory = Candidate::directory(&child, id)?;
        let lease = if *present {
            let folder = ProfileDirectory::open(&child, false)?;
            Some(Candidate::file(&folder, &format!("{worker}.lease"))?)
        } else {
            None
        };
        Ok(Self { directory, lease })
    }

    fn change(&self) -> bool {
        self.directory.change || self.lease.as_ref().is_some_and(|f| f.change)
    }

    fn evidence(&self, worker: &str) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        append(&mut bytes, worker.as_bytes()).ok_or_else(unsafe_object)?;
        append(&mut bytes, &self.directory.evidence).ok_or_else(unsafe_object)?;
        if let Some(file) = &self.lease {
            append(&mut bytes, &file.evidence).ok_or_else(unsafe_object)?;
        }
        Ok(bytes)
    }

    fn retain(self, review: &mut LeaseReview, selected: &mut Vec<Candidate>) {
        review.directories += 1;
        review.change_directories += usize::from(self.directory.change);
        selected.push(self.directory);
        if let Some(lease) = self.lease {
            review.files += 1;
            review.change_files += usize::from(lease.change);
            selected.push(lease);
        }
    }
}

/// Select the first 512 non-private slots from the complete sorted tree.
/// Recheck skipped objects as well as pinned candidates. Only the final
/// batch may include the lease root. No credential contents are read.
pub fn review_next_worker_lease_batch(
    profile: &Path,
    confirm: impl FnOnce(LeaseBatch, &[u8]) -> bool,
) -> io::Result<bool> {
    let root = Root::open(profile, false)?;
    let id = &root.dir.identity;
    let mut snapshot = b"taomni.worker.lease.batch.v1\0".to_vec();
    append_identity(&mut snapshot, file_info(&root.dir.handle, true)?);
    let mut offline = Vec::new();
    for name in ["orchestration.writer.lock", "orchestration.db"] {
        let file = root.dir.open_child(name, READ, 0, OPEN, None)?;
        append_identity(&mut snapshot, root.verify_file(&file)?);
        offline.push(file);
    }
    let base = profile.join("worktrees");
    let path = base.join(".leases");
    let mut report = LeaseBatch::default();
    let worktrees = match Root::pin(&base, false) {
        Ok(root) => root,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            confirm(report, &snapshot);
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    append_identity(&mut snapshot, file_info(&worktrees.dir.handle, true)?);
    let parent = match Candidate::directory(&path, id) {
        Ok(verified) => verified,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            confirm(report, &snapshot);
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    append(&mut snapshot, &parent.evidence).ok_or_else(unsafe_object)?;
    let workers = inventory(&path, MAX_INVENTORY)?;
    let mut selection = Batch::default();
    let mut kept = Vec::new();
    let mut skipped: Vec<(usize, Range<usize>)> = Vec::new();
    for (index, entry) in workers.iter().enumerate() {
        let slot = Slot::open(&path, id, entry)?;
        let selected = selection
            .observe(&entry.0, slot.change())
            .ok_or_else(unsafe_object)?;
        snapshot.push(u8::from(selected));
        let range = append(&mut snapshot, &slot.evidence(&entry.0)?).ok_or_else(unsafe_object)?;
        if selected {
            slot.retain(&mut report.review, &mut kept);
        } else {
            skipped.push((index, range));
        }
    }
    report.total_workers = workers.len();
    report.selected_workers = selection.selected;
    report.remaining_workers = selection.remaining;
    report.includes_lease_root = selection.include_root();
    snapshot.push(u8::from(report.includes_lease_root));
    if report.includes_lease_root {
        report.review.directories += 1;
        report.review.change_directories += usize::from(parent.change);
    }
    let expected = report.review.change_directories + report.review.change_files;
    if !confirm(report, &snapshot) || expected == 0 {
        return Ok(false);
    }
    // The unselected objects were deliberately not held open across a
    // potentially large scan. Reacquire and match each snapshot before and
    // after the edits. Fail closed even for changes in a later batch.
    let unchanged = || -> io::Result<()> {
        root.verify()?;
        worktrees.verify_container()?;
        for file in &offline {
            root.verify_file(file)?;
        }
        if inventory(&path, MAX_INVENTORY)? != workers {
            return Err(unsafe_object());
        }
        for (index, range) in &skipped {
            let entry = &workers[*index];
            let new = Slot::open(&path, id, entry)?;
            if snapshot[range.clone()] != new.evidence(&entry.0)? {
                return Err(unsafe_object());
            }
        }
        Ok(())
    };
    unchanged()?;
    parent.recheck(id)?;
    for item in &kept {
        item.recheck(id)?;
    }
    let descriptor = Descriptor::from_sddl(&id.private_file_sddl())?;
    let mut changed = 0;
    for item in kept.iter().rev() {
        item.apply(id, &descriptor)?;
        changed += usize::from(item.change);
    }
    unchanged()?;
    if report.includes_lease_root {
        parent.apply(id, &descriptor)?;
        changed += usize::from(parent.change);
        unchanged()?;
        parent.verify_applied(id)?;
    } else {
        parent.recheck(id)?;
    }
    for item in &kept {
        item.verify_applied(id)?;
    }
    if changed != expected {
        return Err(unsafe_object());
    }
    Ok(true)
}
