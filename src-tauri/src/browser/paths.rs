//! Filesystem layout for profile-owned browser data (design §8.2).
//!
//! Browser data lives outside `taomni.db` in two separate roots under the
//! resolved app-data directory:
//! - `<data>/browser/private/` — local key, history/recently-closed/checkpoint
//!   database and download task logs. Never included in backups.
//! - `<data>/browser/sites/<profile-id>/` — persistent site data owned by the
//!   native engine driver. Never included in backups.

use super::model::BrowserError;
use crate::plugin::data_contract::is_link;
use crate::runtime::paths::ProfilePaths;
use std::fs;
use std::path::{Path, PathBuf};

pub fn browser_dir(paths: &ProfilePaths) -> PathBuf {
    paths
        .browser_partition
        .clone()
        .unwrap_or_else(|| paths.data.join("browser"))
}

pub fn private_dir(paths: &ProfilePaths) -> PathBuf {
    browser_dir(paths).join("private")
}

pub fn key_path(paths: &ProfilePaths) -> PathBuf {
    private_dir(paths).join("key")
}

pub fn browsing_db_path(paths: &ProfilePaths) -> PathBuf {
    private_dir(paths).join("browsing.sqlite")
}

pub fn downloads_dir(paths: &ProfilePaths) -> PathBuf {
    private_dir(paths).join("downloads")
}

pub fn sites_root(paths: &ProfilePaths) -> PathBuf {
    browser_dir(paths).join("sites")
}

pub fn sites_dir(paths: &ProfilePaths, profile_generation: &str) -> PathBuf {
    sites_root(paths).join(profile_generation)
}

/// Create `browser/private[/sub]` with owner-only permissions and reject
/// symlink/reparse components. Every component below the profile root is
/// checked so a planted link cannot redirect private data elsewhere.
pub(crate) fn ensure_private_dir(
    paths: &ProfilePaths,
    sub: Option<&str>,
) -> Result<PathBuf, BrowserError> {
    let mut dir = private_dir(paths);
    ensure_beneath(&paths.data, &dir, true)?;
    if let Some(sub) = sub {
        if sub.is_empty() || sub.contains('/') || sub.contains('\\') || sub == "." || sub == ".." {
            return Err(BrowserError::storage("private-dir"));
        }
        dir.push(sub);
        ensure_component(&dir)?;
    }
    Ok(dir)
}

/// Validate every component under a trusted app root, including Windows
/// reparse points. Inspection for deletion must not create a missing tree.
pub(crate) fn ensure_beneath(
    root: &Path,
    destination: &Path,
    create: bool,
) -> Result<bool, BrowserError> {
    let bad = || BrowserError::storage("private-dir");
    let relative = destination.strip_prefix(root).map_err(|_| bad())?;
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(bad());
    }
    if create && !root.exists() {
        fs::create_dir_all(root).map_err(|_| bad())?;
    }
    let mut current = root.to_owned();
    let chain = std::iter::once(root.to_owned()).chain(relative.components().map(|c| {
        current.push(c);
        current.clone()
    }));
    for dir in chain {
        if create {
            ensure_component(&dir)?;
        } else {
            match fs::symlink_metadata(dir) {
                Ok(m) if m.is_dir() && !is_link(&m) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                _ => return Err(bad()),
            }
        }
    }
    Ok(true)
}

fn ensure_component(dir: &Path) -> Result<(), BrowserError> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) => {
            if is_link(&metadata) || !metadata.is_dir() {
                return Err(BrowserError::storage("private-dir"));
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match fs::create_dir(dir) {
            Ok(()) => {
                set_owner_only_dir(dir)?;
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure_component(dir)
            }
            Err(_) => Err(BrowserError::storage("private-dir")),
        },
        Err(_) => Err(BrowserError::storage("private-dir")),
    }
}

fn set_owner_only_dir(dir: &Path) -> Result<(), BrowserError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|_| BrowserError::storage("private-dir"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

/// Normalize a candidate browser profile id for the site-data directory.
/// Only lowercase hex/uuid-like identifiers are accepted so the path can never
/// escape `browser/sites`.
pub fn safe_profile_id(generation: &str) -> String {
    let cleaned: String = generation
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(dir: &tempfile::TempDir) -> ProfilePaths {
        ProfilePaths::isolated(dir.path())
    }

    #[test]
    fn private_directories_are_created_owner_only_and_never_follow_links() {
        let dir = tempfile::tempdir().unwrap();
        let profile = paths(&dir);
        let private = ensure_private_dir(&profile, None).unwrap();
        assert_eq!(private, dir.path().join("browser/private"));
        let downloads = ensure_private_dir(&profile, Some("downloads")).unwrap();
        assert_eq!(downloads, dir.path().join("browser/private/downloads"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&private).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        // Idempotent.
        assert!(ensure_private_dir(&profile, None).is_ok());
        // A symlinked component is rejected instead of followed.
        let other = tempfile::tempdir().unwrap();
        let linked = paths(&other);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), other.path().join("browser")).unwrap();
            assert!(ensure_private_dir(&linked, None).is_err());
        }
        assert!(ensure_private_dir(&profile, Some("../escape")).is_err());
    }

    #[test]
    fn sites_directory_is_scoped_by_profile_generation() {
        let dir = tempfile::tempdir().unwrap();
        let profile = paths(&dir);
        let id = safe_profile_id("7a1b2c3d-0000-4000-8000-000000000001");
        assert_eq!(
            sites_dir(&profile, &id),
            dir.path()
                .join("browser/sites/7a1b2c3d-0000-4000-8000-000000000001")
        );
        assert_eq!(safe_profile_id("../../etc"), "etc");
        assert_eq!(safe_profile_id(""), "default");
    }
}
