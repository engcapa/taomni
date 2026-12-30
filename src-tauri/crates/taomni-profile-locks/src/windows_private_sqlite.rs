//! SQLite opens the database by name and creates its own journals. Keep the
//! actual directory chain and primary file open without FILE_SHARE_DELETE.
//! Require private inheritance before SQLite can create any child. The SQLite
//! VFS owns journal lifetimes, so validate existing children without pinning
//! a journal across a checkpoint, rollback or close.
use super::*;

pub fn create_sqlite_directory(path: &Path) -> io::Result<()> {
    let identity = LogonIdentity::current()?;
    create_directory_with_descriptor(path, &identity.sqlite_directory_sddl())?;
    Root::open(path, true).map(drop)
}

struct Root {
    dir: ProfileDirectory,
    _parents: Vec<File>,
}

impl Root {
    fn open(path: &Path, write: bool) -> io::Result<Self> {
        let root = Self::pin(path, write)?;
        root.verify()?;
        Ok(root)
    }

    fn pin(path: &Path, write: bool) -> io::Result<Self> {
        use std::path::{Component, Prefix};
        if !path.is_absolute()
            || !matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(unsafe_object());
        }
        let mut parents = Vec::new();
        // Pin from the volume down, rejecting junctions at every level.
        let ancestors: Vec<_> = path.ancestors().skip(1).collect();
        for ancestor in ancestors.into_iter().rev().skip(1) {
            parents.push(open_directory(ancestor, false)?);
        }
        let dir = ProfileDirectory::open(path, write)?;
        let canonical = local_drive(&dir.handle)?;
        let requested = path.to_str().ok_or_else(unsafe_object)?.replace('/', "\\");
        if !canonical
            .to_str()
            .ok_or_else(unsafe_object)?
            .trim_start_matches(r"\\?\")
            .eq_ignore_ascii_case(requested.trim_start_matches(r"\\?\"))
        {
            return Err(unsafe_object());
        }
        let root = Self {
            dir,
            _parents: parents,
        };
        root.verify_container()?;
        Ok(root)
    }

    fn verify(&self) -> io::Result<()> {
        self.verify_container()?;
        if !self
            .dir
            .identity
            .verify_sqlite_acl(self.dir.handle.as_handle(), true)
        {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn verify_container(&self) -> io::Result<()> {
        self.dir.verify_root()?;
        for ancestor in &self.dir._inheritance {
            if self
                .dir
                .identity
                .verified_ancestor_acl(ancestor.as_handle())
                .is_none()
            {
                return Err(unsafe_object());
            }
        }
        Ok(())
    }

    fn verify_file(&self, file: &File) -> io::Result<FileInformation> {
        let info = file_info(file, false)?;
        if !self.dir.identity.verify_sqlite_acl(file.as_handle(), false) {
            return Err(unsafe_object());
        }
        Ok(info)
    }

    fn existing(&self, name: &str, write: bool) -> io::Result<Option<File>> {
        let access = if write { READ | WRITE } else { READ };
        match self
            .dir
            .open_child(name, access, SHARE_READ | SHARE_WRITE, OPEN, None)
        {
            Ok(file) => {
                self.verify_file(&file)?;
                Ok(Some(file))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn open_primary(&self, name: &str, write: bool) -> io::Result<File> {
        if let Some(file) = self.existing(name, write)? {
            return Ok(file);
        }
        if !write {
            return Err(io::ErrorKind::NotFound.into());
        }
        let sd = Descriptor::from_sddl(&self.dir.identity.private_file_sddl())?;
        let file = self.dir.open_child(
            name,
            READ | WRITE,
            SHARE_READ | SHARE_WRITE,
            CREATE,
            Some(&sd),
        )?;
        self.verify_file(&file)?;
        Ok(file)
    }

    fn verify_named(&self, name: &str, pinned: &File) -> io::Result<()> {
        self.verify()?;
        let file = self.existing(name, false)?.ok_or_else(unsafe_object)?;
        let id = |i: FileInformation| (i.volume_serial_number, i.index_high, i.index_low);
        if id(self.verify_file(&file)?) != id(self.verify_file(pinned)?) {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn journals(&self, name: &str) -> io::Result<bool> {
        let mut any = false;
        for suffix in ["-journal", "-wal", "-shm"] {
            any |= self.existing(&format!("{name}{suffix}"), false)?.is_some();
        }
        Ok(any)
    }
}

/// Pin the whole directory chain while a restore transaction replaces the
/// primary file. A PrivateSqlite guard would block that very replacement.
/// Inspect each current name with the same policy as the ordinary writer.
pub struct PrivateSqliteDirectory(Root);

impl PrivateSqliteDirectory {
    pub fn open(path: &Path) -> io::Result<Self> {
        Root::open(path, true).map(Self)
    }

    pub fn verify(&self) -> io::Result<()> {
        self.0.verify()
    }

    pub fn member_exists(&self, name: &str) -> io::Result<bool> {
        self.verify()?;
        self.0.existing(name, false).map(|entry| entry.is_some())
    }
}

pub struct PrivateWriter {
    file: File,
    name: String,
    root: Root,
}

impl PrivateWriter {
    pub fn open(path: &Path) -> io::Result<Self> {
        let (dir, name) = parts(path)?;
        let root = Root::open(dir, true)?;
        let file = root.open_primary(name, true)?;
        Ok(Self {
            root,
            file,
            name: name.into(),
        })
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn verify(&self) -> io::Result<()> {
        self.root.verify_named(&self.name, &self.file)
    }
}

pub struct PrivateSqlite {
    file: File,
    name: String,
    root: Root,
}

impl PrivateSqlite {
    pub fn open(path: &Path, write: bool) -> io::Result<Self> {
        let (parent, name) = parts(path)?;
        let root = Root::open(parent, write)?;
        if root.journals(name)? && root.existing(name, false)?.is_none() {
            return Err(unsafe_object());
        }
        let file = root.open_primary(name, write)?;
        let guard = Self {
            file,
            name: name.into(),
            root,
        };
        guard.verify()?;
        Ok(guard)
    }

    pub fn verify(&self) -> io::Result<()> {
        self.root.verify_named(&self.name, &self.file)?;
        self.root.journals(&self.name).map(drop)
    }
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn SetKernelObjectSecurity(
        handle: RawHandle,
        information: u32,
        security_descriptor: *mut c_void,
    ) -> i32;
}

const PROFILE_FILES: [&str; 5] = [
    "orchestration.writer.lock",
    "orchestration.db",
    "orchestration.db-wal",
    "orchestration.db-shm",
    "orchestration.db-journal",
];

struct Candidate {
    file: File,
    name: &'static str,
    review: Vec<u8>,
}

fn append_identity(bytes: &mut Vec<u8>, info: FileInformation) {
    for field in [
        info.volume_serial_number,
        info.index_high,
        info.index_low,
        info.creation_time[0],
        info.creation_time[1],
        info.last_write_time[0],
        info.last_write_time[1],
        info.file_size_high,
        info.file_size_low,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
}

fn file_review(root: &Root, file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = root.dir.identity.legacy_read_acl(file.as_handle())?;
    append_identity(&mut bytes, file_info(file, false)?);
    Ok(bytes)
}

/// Exclusively pin the SQLite family before offering any changes. The caller
/// must compare a fresh review with the previous explicit confirmation. Review
/// material contains ACLs: hash locally and never publish the bytes. A failure
/// may have tightened some files; re-preview instead of restoring shared ACLs.
pub fn review_orchestration_acl(
    path: &Path,
    confirm: impl FnOnce(&[&'static str], &[u8]) -> bool,
) -> io::Result<bool> {
    review_profile_acl(path, false, confirm)
}

#[path = "windows_lease_review.rs"]
mod lease_review;
pub use lease_review::{
    LeaseBatch, LeaseReview, review_next_worker_lease_batch, review_worker_lease_acl,
};

#[path = "windows_worker_leases.rs"]
mod worker_leases;
pub use worker_leases::{remove_worker_lease_if, write_worker_lease};

#[path = "windows_safety_copy.rs"]
mod safety_copy;
pub use crate::committed_journal::{
    JournalMember, JournalReview, ReplacementProgress, RotationProgress,
};
pub use crate::previous_agent::{PreviousCopies, PreviousCopy};
pub use crate::restore_parent::{RestoreParent, RestoreParents};
pub use crate::safety_copy::SafetyCopyReview;
pub use crate::staged_archive::StagedArchiveReview;
pub use safety_copy::pending_agent_restore;
pub use safety_copy::{
    inspect_previous_agents, inspect_restore_parents, list_previous_agents_offline,
    list_restore_parents_offline, review_closed_agent_member, review_committed_agent_member,
    review_previous_agent_acl, review_published_agent_member, review_replaced_agent_member,
    review_restore_parent_acl, review_rotating_agent_member, review_safety_copy_acl,
    review_staged_archive_acl, review_uncommitted_agent_member, staged_archive_needs_review,
};

#[path = "windows_directory_review.rs"]
mod directory_review;
const WRITE_DAC: u32 = 0x0004_0000;

fn apply_dacl(file: &File, descriptor: &Descriptor) -> io::Result<()> {
    const DACL_SECURITY_INFORMATION: u32 = 4;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
    let ok = unsafe {
        SetKernelObjectSecurity(
            file.as_raw_handle(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor.0,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Including the shared desktop directory requires a separate CLI opt-in.
/// Pin all desktop database markers offline, but only change the root and
/// named Agent files. This is not recursive remediation of other modules.
pub fn review_profile_acl(
    path: &Path,
    include_root: bool,
    confirm: impl FnOnce(&[&'static str], &[u8]) -> bool,
) -> io::Result<bool> {
    let mut root = Root::pin(path, false)?;
    let directory = if include_root {
        Some(directory_review::DirectoryReview::pin(path, &root)?)
    } else {
        root.verify()?;
        None
    };
    let mut pinned = Vec::new();
    let mut changes = Vec::new();
    let mut snapshot = Vec::new();
    append_identity(&mut snapshot, file_info(&root.dir.handle, true)?);
    if let Some(review) = &directory {
        review.append(&mut snapshot);
    }
    let mut database = false;
    for name in PROFILE_FILES {
        let file = match root.dir.open_child(name, READ | WRITE_DAC, 0, OPEN, None) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if name == "orchestration.db" {
            database = true;
        } else if name.starts_with("orchestration.db-") && !database {
            return Err(unsafe_object());
        }
        let info = file_info(&file, false)?;
        snapshot.extend_from_slice(name.as_bytes());
        snapshot.push(0);
        append_identity(&mut snapshot, info);
        if root.dir.identity.verify_sqlite_acl(file.as_handle(), false) {
            snapshot.push(0);
            pinned.push(file);
        } else {
            let review = file_review(&root, &file)?;
            snapshot.push(1);
            snapshot.extend_from_slice(&(review.len() as u64).to_le_bytes());
            snapshot.extend_from_slice(&review);
            changes.push(Candidate { file, name, review });
        }
    }
    root.verify_container()?;
    let mut names = changes.iter().map(|entry| entry.name).collect::<Vec<_>>();
    if directory.as_ref().is_some_and(|review| review.change) {
        names.insert(0, ".");
    }
    if !confirm(&names, &snapshot) || names.is_empty() {
        return Ok(false);
    }
    if let Some(review) = &directory {
        review.recheck(&root)?;
    }
    for entry in &changes {
        if file_review(&root, &entry.file)? != entry.review {
            return Err(unsafe_object());
        }
    }
    for file in &pinned {
        root.verify_file(file)?;
    }
    // Protect existing files first. A partial failure leaves the nonprivate
    // root unchanged and therefore still denied by the SQLite opener.
    let sd = Descriptor::from_sddl(&root.dir.identity.private_file_sddl())?;
    for entry in &changes {
        root.verify_container()?;
        if file_review(&root, &entry.file)? != entry.review {
            return Err(unsafe_object());
        }
        apply_dacl(&entry.file, &sd)?;
        if !root
            .dir
            .identity
            .verify_private_file_dacl(entry.file.as_handle())
        {
            return Err(unsafe_object());
        }
    }
    if let Some(review) = &directory {
        review.apply(&mut root)?;
    }
    root.verify()?;
    for file in pinned.iter().chain(changes.iter().map(|entry| &entry.file)) {
        root.verify_file(file)?;
    }
    Ok(true)
}
