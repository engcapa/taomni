//! Couple cleanup to the exact issuance. A delayed stop or failed resume
//! must not remove a newer lease that uses the same dispatch path.
use super::{
    contract::OrchestrationError,
    provider_private::{unavailable, valid_dispatch_id},
};
use sha2::{Digest, Sha256};
use std::{
    ops::Deref,
    path::{Path, PathBuf},
    sync::Mutex,
};
use zeroize::Zeroizing;

static LEASE_WRITER: Mutex<()> = Mutex::new(());
const MAX_BYTES: usize = 128;

#[derive(Clone)]
pub(super) struct PublishedLease {
    path: PathBuf,
    digest: [u8; 32],
}

impl Deref for PublishedLease {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for PublishedLease {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl PublishedLease {
    pub(super) fn publish(
        base: &Path,
        dispatch: &str,
        token: &str,
    ) -> Result<Self, OrchestrationError> {
        if !valid_dispatch_id(dispatch)
            || token.is_empty()
            || token.len() >= MAX_BYTES
            || token.bytes().any(|b| !b.is_ascii_graphic())
        {
            return Err(unavailable());
        }
        let _guard = LEASE_WRITER.lock().map_err(|_| unavailable())?;
        let raw = Zeroizing::new(format!("{token}\n"));
        let path = write(base, dispatch, raw.as_bytes())?;
        Ok(Self {
            path,
            digest: Sha256::digest(raw.as_bytes()).into(),
        })
    }

    pub(super) fn retire(&self) -> bool {
        let Ok(_guard) = LEASE_WRITER.lock() else {
            return false;
        };
        let Some(dir) = self.path.parent() else {
            return false;
        };
        let Some(id) = dir
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|v| valid_dispatch_id(v))
        else {
            return false;
        };
        let Some(base) = dir.parent().and_then(Path::parent) else {
            return false;
        };
        if self.path != base.join(".leases").join(id).join(format!("{id}.lease")) {
            return false;
        }
        let matches = |bytes: &[u8]| <[u8; 32]>::from(Sha256::digest(bytes)) == self.digest;
        #[cfg(windows)]
        return taomni_profile_locks::windows_private_files::remove_worker_lease_if(
            base, id, matches,
        )
        .unwrap_or(false);
        #[cfg(unix)]
        return retire_unix(dir, id, matches).is_ok();
        #[cfg(not(any(unix, windows)))]
        false
    }

    #[cfg(test)]
    pub(crate) fn into_path(self) -> PathBuf {
        self.path
    }
}

#[cfg(windows)]
fn write(base: &Path, dispatch: &str, bytes: &[u8]) -> Result<PathBuf, OrchestrationError> {
    taomni_profile_locks::windows_private_files::write_worker_lease(base, dispatch, bytes)
        .map_err(|_| unavailable())
}

#[cfg(not(any(unix, windows)))]
fn write(_: &Path, _: &str, _: &[u8]) -> Result<PathBuf, OrchestrationError> {
    Err(unavailable())
}

#[cfg(unix)]
fn write(base: &Path, dispatch: &str, bytes: &[u8]) -> Result<PathBuf, OrchestrationError> {
    use super::provider_private::{
        ensure_lease_root, ensure_private_directory, write_private_file,
    };
    std::fs::create_dir_all(base).map_err(|_| unavailable())?;
    let base = base.canonicalize().map_err(|_| unavailable())?;
    let leases = base.join(".leases");
    ensure_lease_root(&leases)?;
    let dir = leases.join(dispatch);
    ensure_private_directory(&dir)?;
    let path = dir.join(format!("{dispatch}.lease"));
    write_private_file(&path, bytes)?;
    Ok(path)
}

#[cfg(unix)]
fn retire_unix(
    dir: &Path,
    id: &str,
    matches: impl FnOnce(&[u8]) -> bool,
) -> Result<(), OrchestrationError> {
    use super::provider_private::private_directory;
    use std::{
        ffi::CString,
        fs::{File, OpenOptions},
        io::Read,
        os::unix::{
            fs::{MetadataExt, OpenOptionsExt},
            io::{AsRawFd, FromRawFd},
        },
    };
    private_directory(dir.parent().ok_or_else(unavailable)?)?;
    private_directory(dir)?;
    let parent = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(dir)
        .map_err(|_| unavailable())?;
    let meta = parent.metadata().map_err(|_| unavailable())?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(unavailable());
    }
    let name = CString::new(format!("{id}.lease")).map_err(|_| unavailable())?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(unavailable());
    }
    // SAFETY: openat returned a new owned descriptor above.
    let mut file = unsafe { File::from_raw_fd(fd) };
    let stat = file.metadata().map_err(|_| unavailable())?;
    if !stat.is_file()
        || stat.nlink() != 1
        || stat.uid() != meta.uid()
        || stat.mode() & 0o077 != 0
        || stat.len() > MAX_BYTES as u64
    {
        return Err(unavailable());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_BYTES + 1));
    (&mut file)
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    if bytes.len() != stat.len() as usize || !matches(&bytes) {
        return Err(unavailable());
    }
    let mut current = std::mem::MaybeUninit::<libc::stat>::uninit();
    if unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            current.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(unavailable());
    }
    // SAFETY: fstatat initialized current on success.
    let current = unsafe { current.assume_init() };
    if current.st_dev as u64 != stat.dev()
        || current.st_ino as u64 != stat.ino()
        || current.st_nlink != 1
        || unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) } != 0
    {
        return Err(unavailable());
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn r104_retirement_is_bound_to_the_original_publication() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        for invalid in ["", "a\nb", "\t", &"a".repeat(MAX_BYTES)] {
            assert!(PublishedLease::publish(base, "disp-1", invalid).is_err());
        }
        assert!(!base.join(".leases").exists());
        let first = PublishedLease::publish(base, "disp-1", "one").unwrap();
        let next = PublishedLease::publish(base, "disp-1", "two").unwrap();
        assert_eq!(first.path, next.path);
        assert!(!first.retire());
        assert_eq!(fs::read(&next).unwrap(), b"two\n");
        assert!(next.retire());
        assert!(!next.exists());
        assert!(!next.retire());
    }

    #[test]
    fn r104_untrusted_or_linked_lease_objects_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let lease = PublishedLease::publish(dir.path(), "disp-2", "fixture").unwrap();
        let alias = dir.path().join("alias");
        fs::hard_link(&lease, &alias).unwrap();
        assert!(!lease.retire());
        fs::remove_file(&alias).unwrap();
        fs::set_permissions(&lease, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!lease.retire());
        fs::rename(&lease, &alias).unwrap();
        symlink(&alias, &lease).unwrap();
        assert!(!lease.retire());
        assert!(lease.is_symlink());
        assert_eq!(fs::read(&alias).unwrap(), b"fixture\n");
    }
}
