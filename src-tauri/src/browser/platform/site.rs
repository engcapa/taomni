//! Profile-scoped website-data directory identity for the native browser.
//!
//! Site data lives under `<app-data>/browser/sites/<profile-id>/` (data) and
//! `<app-cache>/browser/sites/<profile-id>/` (cache). The profile id is the
//! first 16 hex characters of SHA-256 over the canonical application data
//! directory, so two profiles (for example the production profile and an
//! isolated QA `NEWMOB_DATA_DIR`) never share cookies, storage or caches. It
//! is derived only from the data path — never from a remote URL or user input
//! — and is independent of the trusted shell WebView's own data directory.
//!
//! The driver does not create these directories in `Driver::new`; they are
//! created lazily on the first view and removed by `clear_site_data`.

use crate::browser::model::BrowserError;
use crate::runtime::paths::ProfilePaths;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const PROFILE_ID_LENGTH: usize = 16;

/// Stable profile id for the given application data directory.
pub fn profile_id(data_dir: &Path) -> String {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    hex::encode(&digest[..PROFILE_ID_LENGTH / 2])
}

/// Directories used by the profile's isolated WebKit context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePaths {
    /// `<app-data>/browser/sites/<profile-id>`.
    pub root: PathBuf,
    /// WebKit `base-data-directory` (cookies, local storage, IndexedDB, ...).
    pub data: PathBuf,
    /// WebKit `base-cache-directory`.
    pub cache: PathBuf,
}

impl SitePaths {
    pub fn for_profile(paths: &ProfilePaths) -> Self {
        let id = profile_id(&paths.data);
        let root = paths.data.join("browser").join("sites").join(&id);
        let data = root.join("data");
        let cache = paths
            .cache
            .join("browser")
            .join("sites")
            .join(&id)
            .join("cache");
        Self { root, data, cache }
    }

    /// Create the isolated data and cache roots (0700 on Unix). Failure is
    /// reported as `STORAGE_FAILED`; the view is not created with a shared or
    /// default directory.
    pub fn ensure(&self) -> Result<(), BrowserError> {
        create_private_dir(&self.data)?;
        create_private_dir(&self.cache)?;
        Ok(())
    }

    /// Remove the isolated site directories. Missing directories are fine.
    pub fn remove(&self) -> Result<(), BrowserError> {
        remove_dir_if_present(&self.root)?;
        if let Some(cache_root) = self.cache.parent() {
            remove_dir_if_present(cache_root)?;
        }
        Ok(())
    }
}

fn storage_failed(detail: &str) -> BrowserError {
    BrowserError::storage(detail)
}

fn create_private_dir(path: &Path) -> Result<(), BrowserError> {
    if path.is_dir() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder
            .create(path)
            .map_err(|_| storage_failed("site-dir"))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path).map_err(|_| storage_failed("site-dir"))?;
    }
    Ok(())
}

fn remove_dir_if_present(path: &Path) -> Result<(), BrowserError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                // Never follow a symlink planted in the profile data tree.
                std::fs::remove_file(path).map_err(|_| storage_failed("site-clear"))?;
                return Ok(());
            }
            std::fs::remove_dir_all(path).map_err(|_| storage_failed("site-clear"))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(storage_failed("site-clear")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_profile(dir: &Path) -> ProfilePaths {
        ProfilePaths {
            data: dir.join("data"),
            config: dir.join("config"),
            cache: dir.join("cache"),
            plugins: dir.join("data").join("plugins"),
        }
    }

    #[test]
    fn profile_id_is_stable_hex_and_differs_between_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("profile-a");
        let b = dir.path().join("profile-b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let id_a = profile_id(&a);
        let id_b = profile_id(&b);
        assert_eq!(id_a.len(), PROFILE_ID_LENGTH);
        assert!(id_a.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_eq!(id_a, profile_id(&a));
        assert_ne!(id_a, id_b);
    }

    #[test]
    fn site_directories_are_profile_scoped_under_app_data_and_cache() {
        let dir = tempfile::tempdir().unwrap();
        let paths = temp_profile(dir.path());
        let site = SitePaths::for_profile(&paths);
        assert!(
            site.data
                .starts_with(paths.data.join("browser").join("sites"))
        );
        assert!(
            site.cache
                .starts_with(paths.cache.join("browser").join("sites"))
        );
        assert!(site.root.starts_with(&paths.data));
        assert_ne!(site.data, paths.data.join("webview"));
    }

    #[test]
    fn ensure_creates_private_directories_and_remove_cleans_them() {
        let dir = tempfile::tempdir().unwrap();
        let paths = temp_profile(dir.path());
        let site = SitePaths::for_profile(&paths);
        site.ensure().unwrap();
        assert!(site.data.is_dir());
        assert!(site.cache.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&site.data).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        std::fs::write(site.data.join("cookie.txt"), b"x").unwrap();
        site.remove().unwrap();
        assert!(!site.root.exists());
        assert!(!site.cache.exists());
        // Removing twice is a no-op.
        site.remove().unwrap();
    }
}
