//! Read each of the two approved binaries once from a regular file. Neither
//! host pathname is bound into the guest. The same descriptors that have
//! been hashed and sealed are inherited by the namespace launcher.
use crate::orchestration::{contract::OrchestrationError, provider_private::unavailable};
use tokio::process::Command;

type Result<T> = std::result::Result<T, OrchestrationError>;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs::{File, Metadata, OpenOptions},
    io::{Read, Seek, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
};

const ACP_LIMIT: u64 = 256 * 1024 * 1024;
const PTY_LIMIT: u64 = 1024 * 1024 * 1024;

#[derive(PartialEq, Eq)]
pub(in crate::orchestration) struct Identity {
    device: u64,
    inode: u64,
    bytes: u64,
    changed: (i64, i64),
}

impl Identity {
    fn read(m: Metadata) -> Result<Self> {
        if !m.is_file()
            || !(1..=PTY_LIMIT).contains(&m.len())
            || m.mode() & 0o6022 != 0
            || m.mode() & 0o111 == 0
            || m.nlink() != 1
            || (m.uid() != 0 && m.uid() != unsafe { libc::geteuid() })
        {
            return Err(unavailable());
        }
        Ok(Self {
            device: m.dev(),
            inode: m.ino(),
            bytes: m.len(),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }

    pub(in crate::orchestration) fn current(&self, path: &Path) -> bool {
        path.is_absolute()
            && path.canonicalize().is_ok_and(|current| current == path)
            && path
                .symlink_metadata()
                .is_ok_and(|m| Self::read(m).is_ok_and(|now| now == *self))
    }
}

pub(in crate::orchestration) struct Copy {
    file: File,
    source: Identity,
}

impl Copy {
    // The closure owns the file through spawn, including all error paths.
    // CLOEXEC remains set in the parent and in unrelated launches.
    pub(in crate::orchestration) fn mount(
        self,
        command: &mut Command,
        guest: impl AsRef<OsStr>,
    ) -> Identity {
        let Self { file, source } = self;
        command
            .args(["--perms", "0500", "--ro-bind-data"])
            .arg(file.as_raw_fd().to_string())
            .arg(guest.as_ref());
        // SAFETY: in the child, only use fcntl on the inherited descriptor.
        // No locks, allocations, pathname lookups or changes to the parent.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        source
    }

    #[cfg(test)]
    pub(in crate::orchestration) fn contents(&self) -> &File {
        &self.file
    }

    pub(in crate::orchestration) fn current(&self, path: &Path) -> bool {
        self.source.current(path)
    }
}

pub(in crate::orchestration) fn capture(
    path: &Path,
    expected: &str,
    live: &dyn Fn() -> bool,
) -> Result<Copy> {
    capture_bounded(path, expected, live, ACP_LIMIT)
}

pub(in crate::orchestration) fn capture_pty(
    path: &Path,
    expected: &str,
    live: &dyn Fn() -> bool,
) -> Result<Copy> {
    capture_bounded(path, expected, live, PTY_LIMIT)
}

fn capture_bounded(
    path: &Path,
    expected: &str,
    live: &dyn Fn() -> bool,
    maximum: u64,
) -> Result<Copy> {
    if !live() || !path.is_absolute() || path.canonicalize().map_err(|_| unavailable())? != path {
        return Err(unavailable());
    }
    let mut input = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| unavailable())?;
    let source = Identity::read(input.metadata().map_err(|_| unavailable())?)?;
    if source.bytes > maximum || !source.current(path) {
        return Err(unavailable());
    }
    // SAFETY: memfd_create copies the constant C string and returns a fresh
    // file descriptor. Descriptors 0, 1 and 2 may never name executable data.
    let fd = unsafe {
        libc::memfd_create(
            c"offline-program".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(unavailable());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    if fd < 3 {
        return Err(unavailable());
    }
    let mut remaining = source.bytes;
    let mut block = [0; 64 * 1024];
    while remaining > 0 {
        if !live() {
            return Err(unavailable());
        }
        let read = input.read(&mut block).map_err(|_| unavailable())?;
        if read == 0 || read as u64 > remaining {
            return Err(unavailable());
        }
        file.write_all(&block[..read]).map_err(|_| unavailable())?;
        remaining -= read as u64;
    }
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
    if !live() || unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } != 0 {
        return Err(unavailable());
    }
    let actual = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
    if actual < 0
        || actual & seals != seals
        || file.metadata().map_err(|_| unavailable())?.len() != source.bytes
    {
        return Err(unavailable());
    }
    // Verify the immutable file supplied to bwrap, including its length.
    // The digest of the input stream alone would not attest to that file.
    file.rewind().map_err(|_| unavailable())?;
    let mut hash = Sha256::new();
    remaining = source.bytes;
    while remaining > 0 {
        if !live() {
            return Err(unavailable());
        }
        let read = file.read(&mut block).map_err(|_| unavailable())?;
        if read == 0 || read as u64 > remaining {
            return Err(unavailable());
        }
        hash.update(&block[..read]);
        remaining -= read as u64;
    }
    if !live()
        || hex::encode(hash.finalize()) != expected
        || !source.current(path)
        || Identity::read(input.metadata().map_err(|_| unavailable())?)? != source
    {
        return Err(unavailable());
    }
    file.rewind().map_err(|_| unavailable())?;
    Ok(Copy { file, source })
}
