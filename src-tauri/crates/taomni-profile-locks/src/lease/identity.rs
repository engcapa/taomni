//! Recheck the exact original lock objects without creating new paths,
//! acquiring another lock or exposing a file handle to the caller.
use super::{LegacyUpgradeLease, PluginDataLease, PluginSlug, ProfileRoot};
use std::{
    fs::{self, File, OpenOptions},
    path::Path,
};

fn ordinary(path: &Path, directory: bool) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    }
}

fn matches(original: &File, path: &Path) -> bool {
    if !ordinary(path, false) {
        return false;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let Ok(current) = options.open(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(a), Ok(b)) = (original.metadata(), current.metadata()) else {
            return false;
        };
        a.is_file()
            && b.is_file()
            && a.nlink() == 1
            && b.nlink() == 1
            && a.ino() != 0
            && a.ino() == b.ino()
            && a.dev() == b.dev()
    }
    #[cfg(windows)]
    {
        crate::windows_private_files::same_lock_file(original, &current)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (original, current);
        false
    }
}

impl LegacyUpgradeLease {
    /// Verify this held mode lease against the canonical profile lock.
    pub fn is_current_for(&self, root: &ProfileRoot) -> bool {
        ordinary(root.path(), true)
            && matches(&self._lease.0, &root.path().join(".mobile-mode.lock"))
    }
}

impl PluginDataLease {
    /// Refuse reparse points, disappearance, new aliases and replacements.
    pub fn is_current_for(&self, root: &ProfileRoot, slug: &PluginSlug) -> bool {
        let directory = root.path().join(".profile-locks");
        let plugins = directory.join("plugins");
        ordinary(root.path(), true)
            && ordinary(&directory, true)
            && ordinary(&plugins, true)
            && matches(
                &self._lease.0,
                &plugins.join(format!("{}.lock", slug.as_str())),
            )
    }
}
