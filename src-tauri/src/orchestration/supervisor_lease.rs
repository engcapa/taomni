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
    pub(super) owner: Option<super::lease_renewal::Owner>,
    path: PathBuf,
    digest: [u8; 32],
    #[cfg(target_os = "linux")]
    delegate_digest: Option<[u8; 32]>,
}

pub(super) struct Original {
    _lock: std::sync::MutexGuard<'static, ()>,
    pub cli: [u8; 32],
    pub delegate: Option<[u8; 32]>,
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
        Self::publish_pair(base, dispatch, token, None)
    }

    pub(super) fn publish_pair(
        base: &Path,
        dispatch: &str,
        token: &str,
        delegate: Option<&str>,
    ) -> Result<Self, OrchestrationError> {
        let valid = |value: &str| {
            !value.is_empty()
                && value.len() < MAX_BYTES
                && value.bytes().all(|b| b.is_ascii_graphic())
        };
        if !valid_dispatch_id(dispatch)
            || !valid(token)
            || delegate.is_some_and(|second| {
                !cfg!(target_os = "linux") || !valid(second) || second == token
            })
        {
            return Err(unavailable());
        }
        let _guard = LEASE_WRITER.lock().map_err(|_| unavailable())?;
        let raw = Zeroizing::new(format!("{token}\n"));
        let path = write(base, dispatch, raw.as_bytes())?;
        let digest = Sha256::digest(raw.as_bytes()).into();
        #[cfg(target_os = "linux")]
        let delegate_digest = if let Some(second) = delegate {
            let other = Zeroizing::new(format!("{second}\n"));
            if let Err(error) = super::provider_private::write_private_file(
                &path.with_extension("delegate.lease"),
                other.as_bytes(),
            ) {
                let _ = retire_unix(path.parent().ok_or_else(unavailable)?, dispatch, |bytes| {
                    bytes == raw.as_bytes()
                });
                return Err(error);
            }
            Some(Sha256::digest(other.as_bytes()).into())
        } else {
            None
        };
        Ok(Self {
            owner: None,
            path,
            digest,
            #[cfg(target_os = "linux")]
            delegate_digest,
        })
    }

    pub(super) fn original(&self, dispatch: &str) -> Result<Original, OrchestrationError> {
        let lock = LEASE_WRITER.lock().map_err(|_| unavailable())?;
        let folder = self.path.parent().ok_or_else(unavailable)?;
        let parent = folder.parent().ok_or_else(unavailable)?;
        if !valid_dispatch_id(dispatch)
            || folder.file_name() != Some(dispatch.as_ref())
            || parent.file_name() != Some(".leases".as_ref())
            || self.path != folder.join(format!("{dispatch}.lease"))
        {
            return Err(unavailable());
        }
        let checked = |path: &Path, expected: [u8; 32]| {
            #[cfg(unix)]
            use super::lease_renewal::source::read_private;
            #[cfg(windows)]
            use taomni_profile_locks::windows_private_files::read_private;
            let raw = Zeroizing::new(read_private(path, MAX_BYTES).map_err(|_| unavailable())?);
            if <[u8; 32]>::from(Sha256::digest(&*raw)) != expected {
                return Err(unavailable());
            }
            Ok(())
        };
        checked(&self.path, self.digest)?;
        #[cfg(target_os = "linux")]
        let delegate = self.delegate_digest;
        #[cfg(not(target_os = "linux"))]
        let delegate: Option<[u8; 32]> = None;
        let path = self.path.with_extension("delegate.lease");
        if let Some(digest) = delegate {
            checked(&path, digest)?;
        } else if !path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(unavailable());
        }
        Ok(Original {
            _lock: lock,
            cli: self.digest,
            delegate,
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
        {
            #[cfg(target_os = "linux")]
            let companion = self.delegate_digest.is_none_or(|digest| {
                retire_unix(dir, &format!("{id}.delegate"), |bytes| {
                    <[u8; 32]>::from(Sha256::digest(bytes)) == digest
                })
                .is_ok()
            });
            #[cfg(not(target_os = "linux"))]
            let companion = true;
            return retire_unix(dir, id, matches).is_ok() && companion;
        }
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
