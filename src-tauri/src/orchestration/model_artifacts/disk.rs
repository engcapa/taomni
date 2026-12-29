//! Pin both directories through verification. File existence only gives
//! a byte count, never a digest receipt.
use super::{Error, Model, Result, denied};
use crate::orchestration::{
    local_document::{file_identity, regular_file},
    store::snapshot::Directory,
};
use std::{
    fs::File,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(super) const RESERVE: u64 = 512 * 1024 * 1024;

fn unsafe_file() -> Error {
    super::issue("orch.error.artifactPathUnverified")
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) identity: String,
    pub bytes: u64,
    pub(super) modified: SystemTime,
    pub installed: bool,
}

impl Stamp {
    pub fn read(path: &Path, installed: bool) -> Result<(Self, File)> {
        let (file, meta) = regular_file(path).map_err(|_| unsafe_file())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.mode() & 0o077 != 0 || meta.uid() != unsafe { libc::geteuid() } {
                return Err(unsafe_file());
            }
        }
        let stamp = Self {
            identity: file_identity(&file).map_err(|_| unsafe_file())?,
            bytes: meta.len(),
            modified: meta.modified().map_err(|_| unsafe_file())?,
            installed,
        };
        Ok((stamp, file))
    }
}

pub(super) struct Folder {
    parent: Directory,
    directory: Directory,
    path: PathBuf,
}

impl Folder {
    pub(super) fn open(root: &Path, create: bool) -> Result<Option<Self>> {
        let parent = Directory::open(root).map_err(|_| unsafe_file())?;
        let path = root.join("agent-models");
        let folder = match path.symlink_metadata() {
            Ok(_) => Directory::open(&path),
            Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => Directory::create(&path),
            Err(_) => return Err(unsafe_file()),
        }
        .map_err(|_| unsafe_file())?;
        let dir = Self {
            parent,
            directory: folder,
            path,
        };
        dir.verify()?;
        Ok(Some(dir))
    }

    pub(super) fn verify(&self) -> Result<()> {
        self.parent.verify().map_err(|_| unsafe_file())?;
        self.directory.verify().map_err(|_| unsafe_file())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if self
                .path
                .symlink_metadata()
                .map_err(|_| unsafe_file())?
                .mode()
                & 0o077
                != 0
            {
                return Err(unsafe_file());
            }
        }
        Ok(())
    }

    pub(super) fn path(&self, model: &Model, installed: bool) -> PathBuf {
        let ext = if installed { "gguf" } else { "part" };
        self.path.join(format!("{}.{ext}", model.sha256))
    }

    pub(super) fn inspect(&self, model: &Model) -> Result<Option<Stamp>> {
        self.verify()?;
        let mut result = None;
        for installed in [true, false] {
            let path = self.path(model, installed);
            if self.directory.member(&path).map_err(|_| unsafe_file())? {
                if result.is_some() {
                    // Never choose implicitly between conflicting paths.
                    return Err(unsafe_file());
                }
                result = Some(Stamp::read(&path, installed)?.0);
            }
        }
        Ok(result)
    }

    pub(super) fn free(&self) -> Result<u64> {
        self.verify()?;
        free_bytes(&self.path).ok_or_else(|| super::issue("orch.error.modelSpace"))
    }

    pub(super) fn remove(&self, model: &Model, expected: &Stamp) -> Result<()> {
        if self.inspect(model)?.as_ref() != Some(expected) {
            return Err(denied());
        }
        let file = self.path(model, expected.installed);
        std::fs::remove_file(file).map_err(|_| unsafe_file())?;
        if self.inspect(model)?.is_some() {
            return Err(unsafe_file());
        }
        Ok(())
    }
}

#[cfg(unix)]
fn free_bytes(path: &Path) -> Option<u64> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path and output pointers are valid for the query.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs returned success and initialized the structure.
    let stat = unsafe { stat.assume_init() };
    (stat.f_bavail as u64).checked_mul(stat.f_frsize as u64)
}

#[cfg(windows)]
fn free_bytes(path: &Path) -> Option<u64> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use winapi::{shared::ntdef::ULARGE_INTEGER, um::fileapi::GetDiskFreeSpaceExW};
    let path = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut available = std::mem::MaybeUninit::<ULARGE_INTEGER>::uninit();
    // SAFETY: path is terminated and available points to a writable integer.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            available.as_mut_ptr(),
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return None;
    }
    // SAFETY: a successful call initialized the byte count.
    Some(unsafe { *available.assume_init().QuadPart() })
}

#[cfg(not(any(windows, unix)))]
fn free_bytes(_: &Path) -> Option<u64> {
    None
}
