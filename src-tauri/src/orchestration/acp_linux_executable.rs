//! Read each of the two approved binaries once from a regular file. Neither
//! host pathname is bound into the guest. The same descriptors that have
//! been hashed and sealed are inherited by the namespace launcher.
use super::{Result, unavailable};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata, OpenOptions},
    io::{Read, Seek, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
};

const MAXIMUM: u64 = 256 * 1024 * 1024;

#[derive(PartialEq, Eq)]
pub(super) struct Identity {
    device: u64,
    inode: u64,
    bytes: u64,
    changed: (i64, i64),
}

impl Identity {
    fn read(m: Metadata) -> Result<Self> {
        if !m.is_file()
            || !(1..=MAXIMUM).contains(&m.len())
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

    pub(super) fn current(&self, path: &Path) -> bool {
        path.is_absolute()
            && path.canonicalize().is_ok_and(|current| current == path)
            && path
                .symlink_metadata()
                .is_ok_and(|m| Self::read(m).is_ok_and(|now| now == *self))
    }
}

pub(super) struct Copy {
    pub file: File,
    pub source: Identity,
}

pub(super) fn capture(path: &Path, expected: &str, live: &dyn Fn() -> bool) -> Result<Copy> {
    if !live() || !path.is_absolute() || path.canonicalize().map_err(|_| unavailable())? != path {
        return Err(unavailable());
    }
    let mut input = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| unavailable())?;
    let source = Identity::read(input.metadata().map_err(|_| unavailable())?)?;
    if !source.current(path) {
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
    let mut hash = Sha256::new();
    while remaining > 0 {
        if !live() {
            return Err(unavailable());
        }
        let read = input.read(&mut block).map_err(|_| unavailable())?;
        if read == 0 || read as u64 > remaining {
            return Err(unavailable());
        }
        hash.update(&block[..read]);
        file.write_all(&block[..read]).map_err(|_| unavailable())?;
        remaining -= read as u64;
    }
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW;
    if !live()
        || hex::encode(hash.finalize()) != expected
        || !source.current(path)
        || Identity::read(input.metadata().map_err(|_| unavailable())?)? != source
        || unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } != 0
        || unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) } != seals
    {
        return Err(unavailable());
    }
    file.rewind().map_err(|_| unavailable())?;
    Ok(Copy { file, source })
}
