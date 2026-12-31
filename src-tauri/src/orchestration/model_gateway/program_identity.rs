//! Read and revalidate executable identity without starting a helper.
use super::{Result, denied};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub(in crate::orchestration) fn fingerprint(path: &Path) -> Result<String> {
    fingerprint_while(path, || Ok(())).map(|(digest, _)| digest)
}

// A preflight can outlive the subscription while reading a large program.
// Recheck at bounded intervals and keep the first identity through the second read.
pub(in crate::orchestration) fn fingerprint_while(
    path: &Path,
    current: impl FnMut() -> Result<()>,
) -> Result<(String, std::fs::Metadata)> {
    fingerprint_matching(path, current, |_| true)
}

/// A caller with a narrower approval may reject a changed handle before
/// reading its first byte. The existing eligibility and final checks still apply.
pub(in crate::orchestration) fn fingerprint_matching(
    path: &Path,
    mut current: impl FnMut() -> Result<()>,
    approved: impl FnOnce(&std::fs::Metadata) -> bool,
) -> Result<(String, std::fs::Metadata)> {
    current()?;
    if !path.is_absolute() || path.canonicalize().map_err(|_| denied())? != path {
        return Err(denied());
    }
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| denied())?;
    let m = file.metadata().map_err(|_| denied())?;
    if !m.is_file()
        || m.len() == 0
        || m.len() > 1024 * 1024 * 1024
        || m.mode() & 0o6022 != 0
        || m.mode() & 0o111 == 0
        || (m.uid() != 0 && m.uid() != unsafe { libc::geteuid() })
        || !approved(&m)
    {
        return Err(denied());
    }
    let mut bytes = [0u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut left = m.len();
    while left > 0 {
        let n = file.read(&mut bytes).map_err(|_| denied())?;
        if n == 0 || n as u64 > left {
            return Err(denied());
        }
        if left >> 22 != (left - n as u64) >> 22 {
            current()?;
        }
        left -= n as u64;
        hash.update(&bytes[..n]);
    }
    current()?;
    same_program(path, &m)?;
    Ok((hex::encode(hash.finalize()), m))
}

pub(in crate::orchestration) fn same_program(path: &Path, m: &std::fs::Metadata) -> Result<()> {
    let current = path.symlink_metadata().map_err(|_| denied())?;
    if m.dev() != current.dev()
        || m.ino() != current.ino()
        || m.len() != current.len()
        || m.ctime() != current.ctime()
        || m.ctime_nsec() != current.ctime_nsec()
    {
        return Err(denied());
    }
    Ok(())
}
