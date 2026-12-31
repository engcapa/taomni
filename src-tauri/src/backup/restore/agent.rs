//! Keep the orchestration SQLite family private across staging, replacement
//! and interrupted journal recovery. The live database is pinned separately
//! only while SQLite itself is reading or replaying local retention proofs.
use super::{BackupManifest, paths::no_symlink_ancestors};
use crate::orchestration::store::snapshot::{DATABASE, Directory, MEMBERS, Pinned};
use crate::plugin::data_contract::open_regular;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;

pub(super) const ARCHIVE: &str = "databases/orchestration.db";
const CHANGED: &str = "Agent restore data changed. Keep the recovery files and verify the backup.";
type Result<T> = std::result::Result<T, String>;

pub(super) fn included(manifest: &BackupManifest) -> bool {
    manifest.files.iter().any(|entry| entry.path == ARCHIVE)
}

pub(super) fn member(root: &Path, path: &Path) -> bool {
    path.parent() == Some(root)
        && path
            .file_name()
            .is_some_and(|n| MEMBERS.iter().any(|name| n == *name))
}

pub(super) fn private_child(path: &Path) -> Result<Directory> {
    no_symlink_ancestors(path)?;
    match path.symlink_metadata() {
        Ok(_) => Directory::open(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Directory::create(path),
        Err(_) => Err(CHANGED.into()),
    }
}

// Inspect only fixed destinations that already exist. A read-shared
// legacy Windows backup could otherwise prevent the next startup after
// staging had already promised a restart. The journal still rechecks each
// handle and digest independently during the actual replacement.
pub(super) fn check_safety_copy(profile: &Path) -> Result<()> {
    #[cfg(windows)]
    const ERR: &str = "AGENT_SAFETY_COPY_REVIEW_REQUIRED";
    #[cfg(not(windows))]
    const ERR: &str = "AGENT_SAFETY_COPY_UNVERIFIED";
    fn existing(path: &Path) -> Result<Option<Directory>> {
        no_symlink_ancestors(path)?;
        match path.symlink_metadata() {
            Ok(_) => Directory::open(path).map(Some),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(ERR.into()),
        }
    }
    let parent = profile.join("backups");
    let Some(_parent_guard) = existing(&parent).map_err(|_| ERR)? else {
        return Ok(());
    };
    let old = parent.join("pre_restore_safety_copy");
    if let Some(guard) = existing(&old).map_err(|_| ERR)? {
        guard.family(true).map_err(|_| ERR)?;
    }
    Ok(())
}

pub(super) fn prepare_profile(root: &Path) -> Result<()> {
    no_symlink_ancestors(root)?;
    if let Err(error) = root.symlink_metadata() {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(CHANGED.into());
        }
        std::fs::create_dir_all(root.parent().ok_or(CHANGED)?).map_err(|_| CHANGED)?;
        Directory::create(root)?;
    }
    Directory::open(root)?.family(true)?;
    Ok(())
}

pub(super) fn prepare_staging(
    root: &Path,
    temp: &Path,
    manifest: &BackupManifest,
) -> Result<Option<Directory>> {
    if !included(manifest) {
        return Ok(None);
    }
    no_symlink_ancestors(root)?;
    Directory::open(root)?.family(true)?;
    Directory::create(&temp.join("databases")).map(Some)
}

pub(super) fn inspect_archive_file(path: &Path) -> Result<Pinned> {
    let folder = path.parent().ok_or(CHANGED)?;
    no_symlink_ancestors(path)?;
    let directory = Directory::open(folder)?;
    if path.file_name().is_none_or(|n| n != DATABASE) || !directory.member(path)? {
        return Err(CHANGED.into());
    }
    // The authenticated manifest contains one isolated snapshot. No external
    // WAL or journal may contribute bytes to the SQLite validation.
    for name in &MEMBERS[1..] {
        if directory.member(&folder.join(name))? {
            return Err(CHANGED.into());
        }
    }
    Pinned::existing(path)
}

pub(super) fn verify_saved(path: &Path) -> Result<Directory> {
    no_symlink_ancestors(path)?;
    let directory = Directory::open(path.parent().ok_or(CHANGED)?)?;
    if !directory.member(path)? {
        return Err(CHANGED.into());
    }
    Ok(directory)
}

/// Hash the very bytes copied to a private temporary file. An earlier hash
/// of the staged pathname is insufficient when publication happens later.
pub(super) fn publish(
    src: &Path,
    dst: &Path,
    expected: Option<&str>,
    expected_size: Option<u64>,
    replace: bool,
) -> Result<String> {
    publish_checked(src, dst, expected, expected_size, replace, |_| Ok(())).map(|(hash, _)| hash)
}

// Keep the file returned by persist alive while a committed rotation
// binds the published name to the very object written by this process.
pub(super) fn publish_checked<T>(
    src: &Path,
    dst: &Path,
    expected: Option<&str>,
    expected_size: Option<u64>,
    replace: bool,
    remember: impl FnOnce(std::fs::File) -> Result<T>,
) -> Result<(String, T)> {
    let source = verify_saved(src)?;
    let input = open_regular(src).map_err(|_| CHANGED)?;
    let size = input.metadata().map_err(|_| CHANGED)?.len();
    if expected_size.is_some_and(|bytes| bytes != size) {
        return Err(CHANGED.into());
    }
    no_symlink_ancestors(dst)?;
    let parent = dst.parent().ok_or(CHANGED)?;
    let folder = Directory::open(parent)?;
    if folder.member(dst)? && !replace {
        return Err(CHANGED.into());
    }
    let mut tmp = tempfile::Builder::new()
        .prefix("agent-restore-")
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    if !folder.member(tmp.path())? {
        return Err(CHANGED.into());
    }
    let mut hash = Sha256::new();
    let mut input = input.take(size.checked_add(1).ok_or(CHANGED)?);
    let mut copied = 0u64;
    let mut buf = zeroize::Zeroizing::new(vec![0u8; 64 * 1024]);
    loop {
        let n = input.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        copied = copied.checked_add(n as u64).ok_or(CHANGED)?;
        if copied > size {
            return Err(CHANGED.into());
        }
        hash.update(&buf[..n]);
        tmp.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    let digest = hex::encode(hash.finalize());
    if copied != size || expected.is_some_and(|value| value != digest) {
        return Err(CHANGED.into());
    }
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    if !source.member(src)? || !folder.member(tmp.path())? {
        return Err(CHANGED.into());
    }
    if folder.member(dst)? && !replace {
        return Err(CHANGED.into());
    }
    let published = if replace {
        tmp.persist(dst)
    } else {
        tmp.persist_noclobber(dst)
    }
    .map_err(|e| e.error.to_string())?;
    let witness = remember(published)?;
    if !folder.member(dst)?
        || super::super::manifest::file_sha256(dst).map_err(|_| CHANGED)? != digest
    {
        return Err(CHANGED.into());
    }
    Ok((digest, witness))
}

pub(super) fn apply(src: &Path, dst: &Path, manifest: &BackupManifest) -> Result<()> {
    let mut matching = manifest.files.iter().filter(|entry| entry.path == ARCHIVE);
    let entry = matching.next().ok_or(CHANGED)?;
    if matching.next().is_some() {
        return Err(CHANGED.into());
    }
    let pin = inspect_archive_file(src)?;
    publish(src, dst, Some(&entry.sha256), Some(entry.size_bytes), true)?;
    pin.verify()
}
