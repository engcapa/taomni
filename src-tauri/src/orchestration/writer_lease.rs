//! The persistent writer lock is an owned regular file, not a caller-selected
//! filesystem object. A failed validation never repairs or removes an existing
//! path; another profile may still be using it.

use super::contract::{ErrorCode, OrchestrationError};
use serde_json::json;
#[cfg(not(windows))]
use std::fs::OpenOptions;
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::PrivateWriter;

pub struct WriterLease {
    file: File,
    #[cfg(windows)]
    private: PrivateWriter,
    path: PathBuf,
}

impl Drop for WriterLease {
    fn drop(&mut self) {
        // Explicit unlock avoids an inherited fork/exec descriptor prolonging
        // the lease. The lock path is intentionally never unlinked.
        let _ = self.file.unlock();
    }
}

fn invalid_lock() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        false,
        "orch.error.writerLock",
    )
}

fn validate_file(metadata: &Metadata) -> Result<(), OrchestrationError> {
    if !metadata.is_file() {
        return Err(invalid_lock());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Older versions created the lock with the profile's umask. Allow
        // non-writable legacy read bits, but never a shared writable inode.
        if metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o022 != 0
            || metadata.nlink() != 1
        {
            return Err(invalid_lock());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid_lock());
        }
    }
    Ok(())
}

fn validate_path(path: &Path, file: &File) -> Result<(), OrchestrationError> {
    let opened = file.metadata().map_err(|_| invalid_lock())?;
    let named = path.symlink_metadata().map_err(|_| invalid_lock())?;
    validate_file(&opened)?;
    validate_file(&named)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
            return Err(invalid_lock());
        }
    }
    Ok(())
}

impl WriterLease {
    pub fn try_acquire(data_dir: &Path) -> Result<Self, OrchestrationError> {
        std::fs::create_dir_all(data_dir).map_err(|e| {
            OrchestrationError::new(ErrorCode::RuntimeUnavailable, true, "orch.error.dataDir")
                .with_details(json!({ "reason": e.to_string() }))
        })?;
        let path = data_dir.join("orchestration.writer.lock");
        match path.symlink_metadata() {
            Ok(metadata) => validate_file(&metadata)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(invalid_lock()),
        }
        #[cfg(windows)]
        let private = PrivateWriter::open(&path).map_err(|_| invalid_lock())?;
        #[cfg(windows)]
        let file = private.file().try_clone().map_err(|_| invalid_lock())?;
        #[cfg(not(windows))]
        let file = {
            let mut options = OpenOptions::new();
            options.create(true).read(true).write(true).truncate(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options
                    .mode(0o600)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            }
            options.open(&path).map_err(|_| invalid_lock())?
        };
        validate_path(&path, &file)?;
        if file.try_lock().is_err() {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writerBusy",
            ));
        }
        let lease = Self {
            file,
            path,
            #[cfg(windows)]
            private,
        };
        #[cfg(windows)]
        lease.verify()?;
        validate_path(&lease.path, &lease.file)?;
        Ok(lease)
    }

    #[cfg(windows)]
    pub(super) fn verify(&self) -> Result<(), OrchestrationError> {
        self.private.verify().map_err(|_| invalid_lock())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_lock_is_exclusive_and_keeps_the_same_path_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let first = WriterLease::try_acquire(dir.path()).unwrap();
        let path = first.path().to_owned();
        assert_eq!(
            WriterLease::try_acquire(dir.path())
                .err()
                .unwrap()
                .message_key,
            "orch.error.writerBusy"
        );
        drop(first);
        assert!(path.is_file());
        assert_eq!(WriterLease::try_acquire(dir.path()).unwrap().path(), path);
    }

    #[cfg(unix)]
    #[test]
    fn writer_lock_rejects_linked_or_shared_files_without_modifying_target() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("orchestration.writer.lock");
        let other = dir.path().join("other");
        std::fs::write(&other, b"preserve").unwrap();
        symlink(&other, &path).unwrap();
        assert!(WriterLease::try_acquire(dir.path()).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::hard_link(&other, &path).unwrap();
        assert!(WriterLease::try_acquire(dir.path()).is_err());
        assert_eq!(std::fs::read(&other).unwrap(), b"preserve");
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"legacy").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(WriterLease::try_acquire(dir.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"legacy");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(WriterLease::try_acquire(dir.path()).is_ok());
    }
}
