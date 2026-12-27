//! Private, host-owned provider state. A worker must never be able to redirect a
//! lease or another dispatch's HOME through a link or shared file.
use super::contract::{ErrorCode, OrchestrationError};
use std::path::Path;

pub(super) fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.providerIsolationUnavailable",
    )
}

pub(super) fn valid_dispatch_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[cfg(unix)]
pub(super) fn private_directory(path: &Path) -> Result<(), OrchestrationError> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.symlink_metadata().map_err(|_| unavailable())?;
    if !meta.is_dir()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
        || path.canonicalize().map_err(|_| unavailable())? != path
    {
        return Err(unavailable());
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn private_file(path: &Path) -> Result<(), OrchestrationError> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.symlink_metadata().map_err(|_| unavailable())?;
    if !meta.is_file()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
        || meta.nlink() != 1
        || path.canonicalize().map_err(|_| unavailable())? != path
    {
        return Err(unavailable());
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn ensure_private_directory(path: &Path) -> Result<(), OrchestrationError> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(unavailable()),
    }
    private_directory(path)
}

/// R12 created the shared .leases parent with the host umask and protected
/// each individual lease directory. Upgrade only that legacy parent, using
/// the owned directory descriptor, never chmod through a symlink.
#[cfg(unix)]
pub(super) fn ensure_lease_root(path: &Path) -> Result<(), OrchestrationError> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    if path.file_name() != Some(".leases".as_ref()) {
        return Err(unavailable());
    }
    if ensure_private_directory(path).is_ok() {
        return Ok(());
    }
    if path.canonicalize().map_err(|_| unavailable())? != path {
        return Err(unavailable());
    }
    let dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| unavailable())?;
    let metadata = dir.metadata().map_err(|_| unavailable())?;
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
    {
        return Err(unavailable());
    }
    dir.set_permissions(std::fs::Permissions::from_mode(0o700))
        .map_err(|_| unavailable())?;
    private_directory(path)
}

#[cfg(unix)]
pub(super) fn write_private_file(path: &Path, contents: &[u8]) -> Result<(), OrchestrationError> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(unavailable)?;
    private_directory(parent)?;
    // Do not repair unsafe existing files by chmod: that could change an object
    // outside our state directory. An atomic replacement keeps lease rotation
    // visible to the read-only directory mount in a live sandbox.
    match path.symlink_metadata() {
        Ok(_) => private_file(path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(unavailable()),
    }
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| unavailable())?;
    temp.write_all(contents).map_err(|_| unavailable())?;
    temp.as_file().sync_all().map_err(|_| unavailable())?;
    temp.persist(path).map_err(|_| unavailable())?;
    private_file(path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn refuses_links_shared_permissions_and_linked_lease_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("private");
        ensure_private_directory(&dir).unwrap();
        let path = dir.join("lease");
        write_private_file(&path, b"first").unwrap();
        write_private_file(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        let alias = root.join("alias");
        std::fs::hard_link(&path, &alias).unwrap();
        assert!(write_private_file(&path, b"bad").is_err());
        assert_eq!(std::fs::read(&alias).unwrap(), b"second");
        let linked = root.join("linked");
        symlink(&dir, &linked).unwrap();
        assert!(ensure_private_directory(&linked).is_err());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_private_directory(&dir).is_err());
    }

    #[test]
    fn migrates_only_an_owned_non_writable_legacy_lease_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let leases = root.join(".leases");
        std::fs::create_dir(&leases).unwrap();
        std::fs::set_permissions(&leases, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_lease_root(&leases).unwrap();
        private_directory(&leases).unwrap();
        std::fs::set_permissions(&leases, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(ensure_lease_root(&leases).is_err());
    }
}
