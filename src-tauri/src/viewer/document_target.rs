use super::filesystem::{bounded_read, mtime};
use super::paths::{ScopedRoot, file_name};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Permissions},
    io::{self, Write},
    path::Path,
};
use uuid::Uuid;

use super::MAX_DOCUMENT_BYTES;

#[derive(Debug)]
pub(super) struct DocumentTarget {
    parent: ScopedRoot,
    name: String,
}

#[derive(Debug)]
pub(super) struct Snapshot {
    file: same_file::Handle,
    pub(super) digest: String,
    pub(super) bytes: Vec<u8>,
    pub(super) modified_at: u64,
    permissions: Permissions,
}

impl DocumentTarget {
    pub(super) fn open(
        original: &Path,
        canonical: &Path,
        open_limit: u64,
        original_write: bool,
    ) -> Result<(Self, Snapshot), String> {
        reject_links(original)?;
        crate::workspace::viewer_io::reject_private_document_target(canonical)?;
        let parent = canonical
            .parent()
            .ok_or("read_only: Missing parent directory")?;
        let name = canonical
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or("read_only: Unsupported filename")?;
        let target = Self {
            parent: ScopedRoot::new(parent)?,
            name: file_name(name)?.into(),
        };
        let snapshot = target.read_limited(open_limit)?;
        if original_write {
            if snapshot.permissions.readonly() {
                return Err("read_only: The document is write-protected".into());
            }
            // Verify access without modifying the file. The directory and opened
            // source must still match before publishing a candidate.
            target.check_writable(&snapshot)?;
        }
        Ok((target, snapshot))
    }

    pub(super) fn read(&self) -> Result<Snapshot, String> {
        self.read_limited(MAX_DOCUMENT_BYTES)
    }

    fn read_limited(&self, limit: u64) -> Result<Snapshot, String> {
        self.ensure_parent()?;
        let mut file = self.parent.open(&self.name)?;
        let before = file
            .metadata()
            .map_err(|error| io_error("stat document", error))?;
        check_link_count(&file)?;
        if before.len() > limit {
            return Err(format!(
                "too_large: The document exceeds {} MiB",
                limit >> 20
            ));
        }
        let bytes = bounded_read(&mut file, limit)?;
        let after = file
            .metadata()
            .map_err(|error| io_error("stat document", error))?;
        if bytes.len() as u64 > limit {
            return Err(format!(
                "too_large: The document exceeds {} MiB",
                limit >> 20
            ));
        }
        if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
            return Err("conflict: The document changed while reading".into());
        }
        let identity = same_file::Handle::from_file(file)
            .map_err(|error| io_error("identify document", error))?;
        self.ensure_identity(&identity)?;
        Ok(Snapshot {
            file: identity,
            digest: digest(&bytes),
            bytes,
            modified_at: mtime(&after),
            permissions: after.permissions(),
        })
    }

    pub(super) fn matches(&self, baseline: &Snapshot, observed: &Snapshot) -> Result<(), String> {
        if observed.file != baseline.file || observed.digest != baseline.digest {
            return Err("conflict: The document was replaced or modified on disk".into());
        }
        self.check_writable(observed)
    }

    pub(super) fn replace(
        &self,
        old: &Snapshot,
        bytes: &[u8],
        authorized: impl FnOnce() -> bool,
    ) -> Result<Snapshot, String> {
        let staged = format!(".taomni-document-{}", Uuid::new_v4().simple());
        let mut file = self
            .parent
            .create(&staged)
            .map_err(|error| io_error("stage document", error))?;
        let result = (|| {
            file.write_all(bytes)
                .and_then(|()| file.set_permissions(old.permissions.clone()))
                .and_then(|()| file.sync_all())
                .map_err(|error| io_error("sync candidate document", error))?;
            drop(file);
            let observed = self.read().map_err(|error| format!("conflict: {error}"))?;
            self.matches(old, &observed)?;
            if !authorized() {
                return Err("revoked: The editor session was closed".into());
            }
            self.parent
                .replace_sibling(&staged, &self.name)
                .map_err(|error| io_error("replace document", error))?;
            self.parent.sync_directory().map_err(|error| {
                format!("uncertain: Cannot sync the document directory: {error}")
            })?;
            let confirmed = self.read().map_err(|error| {
                format!("uncertain: Cannot verify the written document: {error}")
            })?;
            if confirmed.digest != digest(bytes) {
                return Err(
                    "uncertain: The written document was changed before verification".into(),
                );
            }
            Ok(confirmed)
        })();
        if result.is_err() {
            self.parent.remove_created(&staged);
        }
        result
    }

    fn ensure_parent(&self) -> Result<(), String> {
        let current = self.parent.is_current()?;
        if !current {
            return Err("conflict: The document directory was replaced".into());
        }
        Ok(())
    }

    fn ensure_identity(&self, file: &same_file::Handle) -> Result<(), String> {
        let reopened = self.parent.open(&self.name)?;
        let reopened = same_file::Handle::from_file(reopened)
            .map_err(|error| io_error("identify document", error))?;
        if *file != reopened {
            return Err("conflict: The document was replaced".into());
        }
        self.ensure_parent()
    }

    fn check_writable(&self, observed: &Snapshot) -> Result<(), String> {
        self.ensure_parent()?;
        let mut options = fs::OpenOptions::new();
        options.write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        }
        let writable = options
            .open(self.parent.path.join(&self.name))
            .map_err(|error| io_error("open document for write", error))?;
        check_link_count(&writable)?;
        let writable = same_file::Handle::from_file(writable)
            .map_err(|error| io_error("identify writable document", error))?;
        if writable != observed.file {
            return Err("conflict: The writable file no longer matches the document".into());
        }
        Ok(())
    }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn reject_links(path: &Path) -> Result<(), String> {
    for entry in path.ancestors().filter(|entry| entry.file_name().is_some()) {
        let metadata = fs::symlink_metadata(entry)
            .map_err(|error| io_error("inspect document path", error))?;
        if crate::plugin::data_contract::is_link(&metadata) {
            return Err("read_only: Linked documents require saving a copy".into());
        }
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn check_link_count(file: &File) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file
        .metadata()
        .map_err(|error| io_error("inspect document identity", error))?;
    if metadata.nlink() != 1 {
        return Err("read_only: Linked documents require saving a copy".into());
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn check_link_count(file: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), info.as_mut_ptr()) } == 0 {
        return Err(io_error(
            "inspect document identity",
            io::Error::last_os_error(),
        ));
    }
    let info = unsafe { info.assume_init() };
    if info.nNumberOfLinks != 1 || info.dwFileAttributes & 0x400 != 0 {
        return Err("read_only: Linked documents require saving a copy".into());
    }
    Ok(())
}

pub(super) fn io_error(action: &str, error: io::Error) -> String {
    let code = if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        "busy"
    } else if error.kind() == io::ErrorKind::PermissionDenied {
        "read_only"
    } else {
        "io"
    };
    format!("{code}: {action}: {error}")
}
