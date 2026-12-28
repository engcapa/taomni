//! Offline, non-recursive repair of Agent-owned lease containers only.
//! Never read credentials, enumerate a worktree, grant a principal new
//! rights or retry a failed handle operation through an unverified path.
use super::*;

use crate::lease_batches::{BATCH_SIZE, valid_worker};
#[path = "windows_lease_batch.rs"]
mod batch;
pub use batch::{LeaseBatch, review_next_worker_lease_batch};

#[derive(Clone, Copy, Default)]
pub struct LeaseReview {
    pub directories: usize,
    pub files: usize,
    pub change_directories: usize,
    pub change_files: usize,
}

struct Candidate {
    handle: File,
    directory: bool,
    change: bool,
    evidence: Vec<u8>,
}

fn inspected(file: &File, directory: bool, id: &LogonIdentity) -> io::Result<(bool, Vec<u8>)> {
    let info = file_info(file, directory)?;
    if !directory && (info.file_size_high != 0 || info.file_size_low > 128) {
        return Err(unsafe_object());
    }
    let change = !id.verify_private_file_dacl(file.as_handle());
    let mut snapshot = vec![u8::from(directory), u8::from(change)];
    append_identity(&mut snapshot, info);
    if change {
        let acl = if directory {
            id.legacy_directory_acl(file.as_handle())?
        } else {
            id.legacy_read_acl(file.as_handle())?
        };
        snapshot.extend_from_slice(&(acl.len() as u64).to_le_bytes());
        snapshot.extend_from_slice(&acl);
    }
    Ok((change, snapshot))
}

impl Candidate {
    fn directory(path: &Path, id: &LogonIdentity) -> io::Result<Self> {
        let handle = OpenOptions::new()
            .access_mode(READ | WRITE_DAC | 0x20)
            .share_mode(SHARE_READ | SHARE_WRITE)
            .custom_flags(DIRECTORY_HANDLE_FLAGS)
            .open(path)?;
        let (change, evidence) = inspected(&handle, true, id)?;
        let resolved = local_drive(&handle)?;
        let requested = path.to_str().ok_or_else(unsafe_object)?.replace('/', "\\");
        if !resolved
            .to_str()
            .ok_or_else(unsafe_object)?
            .trim_start_matches(r"\\?\")
            .eq_ignore_ascii_case(requested.trim_start_matches(r"\\?\"))
        {
            return Err(unsafe_object());
        }
        Ok(Self {
            handle,
            directory: true,
            change,
            evidence,
        })
    }

    fn file(root: &ProfileDirectory, name: &str) -> io::Result<Self> {
        let handle = root.open_child(name, READ | WRITE_DAC, 0, OPEN, None)?;
        let (change, evidence) = inspected(&handle, false, &root.identity)?;
        Ok(Self {
            handle,
            directory: false,
            change,
            evidence,
        })
    }

    fn recheck(&self, id: &LogonIdentity) -> io::Result<()> {
        let (change, evidence) = inspected(&self.handle, self.directory, id)?;
        if change != self.change || evidence != self.evidence {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn apply(&self, id: &LogonIdentity, sd: &Descriptor) -> io::Result<()> {
        self.recheck(id)?;
        if self.change {
            apply_dacl(&self.handle, sd)?;
        }
        self.verify_applied(id)
    }

    fn verify_applied(&self, id: &LogonIdentity) -> io::Result<()> {
        let info = file_info(&self.handle, self.directory)?;
        if !id.verify_private_file_dacl(self.handle.as_handle()) {
            return Err(unsafe_object());
        }
        let mut after = vec![u8::from(self.directory), u8::from(self.change)];
        append_identity(&mut after, info);
        if !self.evidence.starts_with(&after) {
            return Err(unsafe_object());
        }
        Ok(())
    }
}

fn entries(path: &Path, limit: usize) -> io::Result<Vec<String>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(path)? {
        if entries.len() >= limit {
            return Err(unsafe_object());
        }
        entries.push(
            item?
                .file_name()
                .into_string()
                .map_err(|_| unsafe_object())?,
        );
    }
    entries.sort_unstable();
    Ok(entries)
}

fn inventory(path: &Path, limit: usize) -> io::Result<Vec<(String, bool)>> {
    let mut workers = Vec::new();
    for worker in entries(path, limit)? {
        if !valid_worker(&worker) {
            return Err(unsafe_object());
        }
        let child = path.join(&worker);
        // Pin without following a reparse point before enumerating children.
        let _pin = open_directory(&child, false)?;
        let has_file = match entries(&child, 1)?.as_slice() {
            [] => false,
            [file] if *file == format!("{worker}.lease") => true,
            _ => return Err(unsafe_object()),
        };
        workers.push((worker, has_file));
    }
    Ok(workers)
}

/// A private profile, offline Agent database and exclusive writer handle
/// are required. The caller must bind the snapshot to its own explicit
/// confirmation. The evidence is local, including file IDs and ACLs.
pub fn review_worker_lease_acl(
    profile: &Path,
    confirm: impl FnOnce(LeaseReview, &[u8]) -> bool,
) -> io::Result<bool> {
    let root = Root::open(profile, false)?;
    let mut snapshot = b"taomni.worker.lease.acl.v1\0".to_vec();
    append_identity(&mut snapshot, file_info(&root.dir.handle, true)?);
    let mut offline = Vec::new();
    for name in ["orchestration.writer.lock", "orchestration.db"] {
        let file = root.dir.open_child(name, READ, 0, OPEN, None)?;
        append_identity(&mut snapshot, root.verify_file(&file)?);
        offline.push(file);
    }
    let id = &root.dir.identity;
    let base = profile.join("worktrees");
    let path = base.join(".leases");
    let mut candidates = Vec::new();
    let mut workers = Vec::new();
    let mut worktrees = None;
    match Root::pin(&base, false) {
        Ok(dir) => {
            append_identity(&mut snapshot, file_info(&dir.dir.handle, true)?);
            worktrees = Some(dir);
            match Candidate::directory(&path, id) {
                Ok(parent) => {
                    candidates.push(parent);
                    workers = inventory(&path, BATCH_SIZE)?;
                    for (name, has_file) in &workers {
                        let child = path.join(name);
                        candidates.push(Candidate::directory(&child, id)?);
                        snapshot.extend_from_slice(name.as_bytes());
                        snapshot.push(u8::from(*has_file));
                        if *has_file {
                            let folder = ProfileDirectory::open(&child, false)?;
                            candidates.push(Candidate::file(&folder, &format!("{name}.lease"))?);
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut report = LeaseReview::default();
    for item in &candidates {
        if item.directory {
            report.directories += 1;
            report.change_directories += usize::from(item.change);
        } else {
            report.files += 1;
            report.change_files += usize::from(item.change);
        }
        snapshot.extend_from_slice(&(item.evidence.len() as u64).to_le_bytes());
        snapshot.extend_from_slice(&item.evidence);
    }
    if !confirm(report, &snapshot) || report.change_files + report.change_directories == 0 {
        return Ok(false);
    }
    let base_guard = worktrees.as_ref().ok_or_else(unsafe_object)?;
    let check_membership = || -> io::Result<()> {
        root.verify()?;
        base_guard.verify_container()?;
        for file in &offline {
            root.verify_file(file)?;
        }
        if inventory(&path, BATCH_SIZE)? != workers {
            return Err(unsafe_object());
        }
        Ok(())
    };
    check_membership()?;
    for item in &candidates {
        item.recheck(id)?;
    }
    let sd = Descriptor::from_sddl(&id.private_file_sddl())?;
    // Tighten files before their parents, and the shared lease root last.
    let mut changed = 0;
    for item in candidates.iter().rev() {
        item.apply(id, &sd)?;
        changed += usize::from(item.change);
    }
    check_membership()?;
    if changed != report.change_files + report.change_directories {
        return Err(unsafe_object());
    }
    Ok(true)
}
