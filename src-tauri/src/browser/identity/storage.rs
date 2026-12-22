//! Per-identity storage skeleton (TASK-P0).
//!
//! New identity data lives under `<data>/browser/identities/`:
//! - `directory.json` — identity directory, default selection and revision.
//! - `<identity-id>/private/` — per-identity private data (history, keys, ...).
//! - `<identity-id>/sites/` — per-identity engine site data.
//!
//! Legacy `<data>/browser/private/` and `<data>/browser/sites/<profile-gen>/`
//! stay untouched: nothing here reads, migrates, rewrites or deletes them.

use super::super::model::BrowserError;
use crate::plugin::data_contract::is_link;
use crate::runtime::paths::ProfilePaths;
use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::path::{Path, PathBuf};

pub fn identities_root(paths: &ProfilePaths) -> PathBuf {
    paths.data.join("browser").join("identities")
}

pub fn directory_path(paths: &ProfilePaths) -> PathBuf {
    identities_root(paths).join("directory.json")
}

pub fn safe_identity_id(id: &str) -> Result<&str, BrowserError> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        || id == "."
        || id == ".."
    {
        return Err(BrowserError::storage("identity-id"));
    }
    Ok(id)
}

/// Create the identity partition directories with owner-only permissions and
/// reject symlinked components. Existing legacy directories are never opened
/// or rewritten.
pub fn ensure_identity_partition(
    paths: &ProfilePaths,
    identity_id: &str,
) -> Result<PathBuf, BrowserError> {
    let safe = safe_identity_id(identity_id)?;
    if !paths.data.is_dir() {
        fs::create_dir_all(&paths.data).map_err(|_| BrowserError::storage("identity-storage"))?;
    }
    let root = ensure_dir_chain(&paths.data, &["browser", "identities"], false)?;
    let partition = ensure_child_dir(&root, safe)?;
    ensure_child_dir(&partition, "private")?;
    ensure_child_dir(&partition, "sites")?;
    Ok(partition)
}

/// Project only browser-owned resources into the selected identity. The
/// application profile itself remains unchanged and is never copied.
pub(crate) fn scoped_paths(
    paths: &ProfilePaths,
    identity_id: &str,
) -> Result<ProfilePaths, BrowserError> {
    let mut scoped = paths.clone();
    scoped.browser_partition = Some(ensure_identity_partition(paths, identity_id)?);
    Ok(scoped)
}

fn ensure_identities_dir(paths: &ProfilePaths) -> Result<PathBuf, BrowserError> {
    if !paths.data.is_dir() {
        fs::create_dir_all(&paths.data).map_err(|_| BrowserError::storage("identity-storage"))?;
    }
    ensure_dir_chain(&paths.data, &["browser", "identities"], false)
}

fn set_owner_only(dir: &Path) -> Result<(), BrowserError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|_| BrowserError::storage("identity-storage"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

fn ensure_dir_chain(
    base: &Path,
    components: &[&str],
    chmod_existing: bool,
) -> Result<PathBuf, BrowserError> {
    let mut dir = base.to_path_buf();
    for component in components {
        dir.push(component);
        ensure_component(&dir, chmod_existing)?;
    }
    Ok(dir)
}

fn ensure_child_dir(parent: &Path, name: &str) -> Result<PathBuf, BrowserError> {
    let dir = parent.join(name);
    ensure_component(&dir, false)?;
    Ok(dir)
}

fn ensure_component(dir: &Path, chmod_existing: bool) -> Result<(), BrowserError> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) => {
            if is_link(&metadata) || !metadata.is_dir() {
                return Err(BrowserError::storage("identity-storage"));
            }
            if chmod_existing {
                set_owner_only(dir)?;
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match fs::create_dir(dir) {
            Ok(()) => set_owner_only(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure_component(dir, chmod_existing)
            }
            Err(_) => Err(BrowserError::storage("identity-storage")),
        },
        Err(_) => Err(BrowserError::storage("identity-storage")),
    }
}

pub fn read_directory_file<T: DeserializeOwned>(
    paths: &ProfilePaths,
) -> Result<Option<T>, BrowserError> {
    use std::io::Read;
    const MAX_BYTES: u64 = 4 * 1024 * 1024;
    if !crate::browser::paths::ensure_beneath(&paths.data, &identities_root(paths), false)? {
        return Ok(None);
    }
    let invalid = || BrowserError::storage("identity-directory");
    let path = directory_path(paths);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if !is_link(&m) && m.is_file() && m.len() <= MAX_BYTES => {}
        _ => return Err(invalid()),
    }
    let mut raw = Vec::new();
    let file = crate::plugin::data_contract::open_regular(&path).map_err(|_| invalid())?;
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|_| invalid())?;
    if raw.len() as u64 > MAX_BYTES {
        return Err(invalid());
    }
    serde_json::from_slice(&raw)
        .map(Some)
        .map_err(|_| invalid())
}

/// Persist the directory with an atomic temp-file rename. A symlinked
/// `directory.json` is rejected instead of followed.
pub fn write_directory_file<T: Serialize>(
    paths: &ProfilePaths,
    value: &T,
) -> Result<(), BrowserError> {
    let root = ensure_identities_dir(paths)?;
    let target = root.join("directory.json");
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        if is_link(&metadata) || !metadata.is_file() {
            return Err(BrowserError::storage("identity-directory"));
        }
    }
    let raw = serde_json::to_vec_pretty(value)
        .map_err(|_| BrowserError::storage("identity-directory"))?;
    let temp = root.join(format!("directory.{}.tmp", uuid::Uuid::new_v4().simple()));
    {
        use std::io::Write;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .map_err(|_| BrowserError::storage("identity-directory"))?;
        if file.write_all(&raw).and_then(|_| file.sync_all()).is_err() {
            drop(file);
            let _ = fs::remove_file(&temp);
            return Err(BrowserError::storage("identity-directory"));
        }
    }
    if fs::rename(&temp, &target).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(BrowserError::storage("identity-directory"));
    }
    Ok(())
}
