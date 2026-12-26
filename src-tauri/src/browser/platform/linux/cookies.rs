//! Profile-scoped persistent cookie storage for the Linux WebKitGTK driver.
//!
//! WebKitGTK does **not** persist cookies unless the context's
//! `CookieManager` is given persistent storage explicitly. The driver enables
//! a private SQLite file inside the profile's isolated site-data directory
//! (`<data>/browser/sites/<profile-id>/data/cookies.sqlite`, owner-only 0700
//! directory) before the first request, so login state survives application
//! restarts without sharing the shell WebView or another profile.
//!
//! The directory lives under the isolated site root that backup/restore never
//! archives and site-data clearing removes, so cookies are excluded from
//! backups by construction. Clearing site data must run through WebKit while
//! a live manager exists; deleting the manager's backing file underneath it
//! can let old in-memory state be flushed back and resurrect a login.

use super::super::site::SitePaths;
use crate::browser::model::BrowserError;
use std::path::PathBuf;
use webkit2gtk::{
    CookieManagerExt, CookiePersistentStorage, WebsiteDataManager, WebsiteDataManagerExt,
};

/// File name of the persistent cookie SQLite database under `sites.data`.
pub(super) const COOKIE_DB_NAME: &str = "cookies.sqlite";

fn storage_error() -> BrowserError {
    BrowserError::storage("cookie-storage")
}

/// Path of the profile's persistent cookie SQLite database.
pub(super) fn cookie_storage_path(sites: &SitePaths) -> PathBuf {
    sites.data.join(COOKIE_DB_NAME)
}

/// Validate the per-profile cookie storage location before handing it to
/// WebKit. The directory must exist as a real (non-symlink) private directory
/// and the cookie file (if it already exists) must not be a symlink or
/// directory. Returns the SQLite path on success.
pub(super) fn validate_cookie_storage(sites: &SitePaths) -> Result<PathBuf, BrowserError> {
    let metadata = std::fs::symlink_metadata(&sites.data).map_err(|_| storage_error())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(storage_error());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            std::fs::set_permissions(&sites.data, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| storage_error())?;
        }
    }
    let path = cookie_storage_path(sites);
    if let Ok(metadata) = std::fs::symlink_metadata(&path) {
        if metadata.file_type().is_symlink() || metadata.is_dir() {
            return Err(storage_error());
        }
    }
    if path.to_str().map_or(true, |value| value.trim().is_empty()) {
        return Err(storage_error());
    }
    Ok(path)
}

/// Point WebKit's `CookieManager` at the profile's persistent SQLite store.
///
/// Must run on the GTK main thread after the non-ephemeral
/// `WebsiteDataManager` is created and before the first request. Failure is
/// returned to the caller so `caps.persistent_sites` can report the limitation
/// honestly instead of claiming persistent logins.
pub(super) fn configure_cookie_persistence(
    manager: &WebsiteDataManager,
    sites: &SitePaths,
) -> Result<PathBuf, BrowserError> {
    let path = validate_cookie_storage(sites)?;
    let Some(cookie_manager) = manager.cookie_manager() else {
        return Err(storage_error());
    };
    let path_str = path.to_str().ok_or_else(storage_error)?;
    cookie_manager.set_persistent_storage(path_str, CookiePersistentStorage::Sqlite);
    Ok(path)
}

/// Clear cookies through WebKit while the manager is alive. `manager.clear`
/// also runs the persistent store removal in the network process; this call
/// covers the in-memory jar so no session cookie survives the clear. It never
/// deletes the backing file underneath the live manager.
pub(super) fn clear_cookie_jar(manager: &WebsiteDataManager) {
    if let Some(cookie_manager) = manager.cookie_manager() {
        #[allow(deprecated)]
        cookie_manager.delete_all_cookies();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::paths::ProfilePaths;

    fn site_paths(dir: &std::path::Path) -> SitePaths {
        let sites = SitePaths::for_profile(&ProfilePaths::isolated(dir));
        sites.ensure().unwrap();
        sites
    }

    #[test]
    fn cookie_database_is_profile_scoped_under_the_isolated_site_dir() {
        let dir = tempfile::tempdir().unwrap();
        let sites = site_paths(dir.path());
        sites.ensure().unwrap();
        let path = cookie_storage_path(&sites);
        assert_eq!(path.parent().unwrap(), sites.data);
        assert!(path.starts_with(&sites.root));
        assert!(path.to_string_lossy().contains("browser/sites/"));
        // Another profile resolves to a different location.
        let other_dir = tempfile::tempdir().unwrap();
        let other = site_paths(other_dir.path());
        assert_ne!(cookie_storage_path(&other), path);
    }

    #[test]
    fn cookie_storage_requires_a_private_real_directory() {
        let dir = tempfile::tempdir().unwrap();
        let sites = site_paths(dir.path());
        sites.ensure().unwrap();
        let path = validate_cookie_storage(&sites).unwrap();
        assert_eq!(path, cookie_storage_path(&sites));

        // A pre-existing directory with broader permissions is tightened.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&sites.data, std::fs::Permissions::from_mode(0o755)).unwrap();
            validate_cookie_storage(&sites).unwrap();
            let mode = std::fs::metadata(&sites.data).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }

        // Symlinks are rejected: never persist cookies outside the profile.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.path().join("outside-cookies.sqlite");
            std::fs::write(&outside, b"secret").unwrap();
            symlink(&outside, cookie_storage_path(&sites)).unwrap();
            assert!(validate_cookie_storage(&sites).is_err());
            std::fs::remove_file(cookie_storage_path(&sites)).unwrap();
        }
        // A directory at the cookie file path is rejected as well.
        std::fs::create_dir(cookie_storage_path(&sites)).unwrap();
        assert!(validate_cookie_storage(&sites).is_err());
        std::fs::remove_dir(cookie_storage_path(&sites)).unwrap();
        assert!(validate_cookie_storage(&sites).is_ok());
    }

    #[test]
    fn missing_or_linked_site_directory_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut sites = site_paths(dir.path());
        std::fs::remove_dir_all(&sites.data).unwrap();
        assert!(validate_cookie_storage(&sites).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real = dir.path().join("real-data");
            std::fs::create_dir_all(&real).unwrap();
            symlink(&real, &sites.data).unwrap();
            assert!(validate_cookie_storage(&sites).is_err());
            std::fs::remove_file(&sites.data).unwrap();
            sites.data = real;
            assert!(validate_cookie_storage(&sites).is_ok());
        }
    }
}

#[cfg(test)]
mod caps_tests {
    use super::*;

    #[test]
    fn caps_report_persistent_cookie_limitation_honestly() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::runtime::paths::ProfilePaths::isolated(dir.path());
        // This is capability policy, not evidence that a live display exists.
        // Exercise both native availability inputs regardless of the CI display.
        let absent = super::super::PlatformDriver::with_engine_info(
            paths.clone(),
            ("fixture".into(), false, Some("display-unavailable")),
        );
        assert!(!absent.caps().persistent_sites);
        assert!(
            absent
                .caps()
                .limitations
                .iter()
                .any(|v| v.detail_id == "display-unavailable")
        );
        let driver =
            super::super::PlatformDriver::with_engine_info(paths, ("fixture".into(), true, None));
        let caps = driver.caps();
        assert!(
            caps.persistent_sites,
            "supported platform advertises persistence"
        );
        assert!(
            !caps
                .limitations
                .iter()
                .any(|item| item.capability == "persistent-sites")
        );

        // Failed CookieManager persistent-storage setup must not fake
        // `persistent_sites: true`.
        driver.inner.set_cookie_limitation(Some("cookie-storage"));
        let caps = driver.caps();
        assert!(!caps.persistent_sites);
        assert!(caps.limitations.iter().any(|item| {
            item.capability == "persistent-sites"
                && item.code == "DEGRADED"
                && item.detail_id == "cookie-storage"
        }));
        driver.inner.set_cookie_limitation(None);
        assert!(driver.caps().persistent_sites);
    }
}
