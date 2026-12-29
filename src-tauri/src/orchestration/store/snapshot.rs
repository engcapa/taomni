//! Orchestration backup and restore use the ordinary Windows SQLite ACL
//! policy. Pin directories during replacement and files during SQLite access.
//! Unix staging directories and files are private from the first byte.
#[cfg(unix)]
use std::fs;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::{
    PrivateSqlite, PrivateSqliteDirectory, create_sqlite_directory,
};

#[cfg(unix)]
const UNSAFE: &str = "Cannot verify Agent snapshot. Check the profile and backup folders and files are owned by your account, have no group or other write access, and contain no links.";
#[cfg(not(unix))]
const UNSAFE: &str = "Agent snapshot ownership or file identity could not be verified";
pub(crate) const DATABASE: &str = "orchestration.db";
pub(crate) const MEMBERS: [&str; 4] = [
    DATABASE,
    "orchestration.db-wal",
    "orchestration.db-shm",
    "orchestration.db-journal",
];
type Result<T> = std::result::Result<T, String>;

/// The outer staging location also contains other private files. Do not
/// inherit the process umask for it, even if only the SQLite child is pinned.
pub(crate) fn temporary(parent: &Path, prefix: &str) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder
        .tempdir_in(parent)
        .map_err(|e| format!("Cannot create private staging directory: {e}"))
}

pub(crate) struct Directory {
    path: PathBuf,
    #[cfg(windows)]
    handle: PrivateSqliteDirectory,
    #[cfg(unix)]
    handle: File,
}

#[cfg(unix)]
fn owner(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // Existing owner-controlled directories may still allow listing. New
    // data files always use 0600 and new staging folders 0700.
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0
}

#[cfg(unix)]
fn same(file: &File, path: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let opened = file.metadata().map_err(|_| UNSAFE)?;
    let named = path.symlink_metadata().map_err(|_| UNSAFE)?;
    if !owner(&opened)
        || !owner(&named)
        || opened.dev() != named.dev()
        || opened.ino() != named.ino()
        || (!opened.is_dir() && (!opened.is_file() || opened.nlink() != 1))
    {
        return Err(UNSAFE.into());
    }
    Ok(())
}

impl Directory {
    pub(crate) fn create(path: &Path) -> Result<Self> {
        #[cfg(windows)]
        create_sqlite_directory(path).map_err(|_| UNSAFE)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(path)
                .map_err(|_| UNSAFE)?;
        }
        #[cfg(not(any(windows, unix)))]
        return Err(UNSAFE.into());
        Self::open(path)
    }

    pub(crate) fn open(path: &Path) -> Result<Self> {
        #[cfg(windows)]
        let handle = PrivateSqliteDirectory::open(path).map_err(|_| UNSAFE)?;
        #[cfg(unix)]
        let handle = {
            use std::os::unix::fs::OpenOptionsExt;
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(path)
                .map_err(|_| UNSAFE)?
        };
        let result = Self {
            path: path.into(),
            #[cfg(any(windows, unix))]
            handle,
        };
        result.verify()?;
        Ok(result)
    }

    pub(crate) fn verify(&self) -> Result<()> {
        #[cfg(windows)]
        self.handle.verify().map_err(|_| UNSAFE)?;
        #[cfg(unix)]
        same(&self.handle, &self.path)?;
        Ok(())
    }

    pub(crate) fn member(&self, path: &Path) -> Result<bool> {
        self.verify()?;
        if path.parent() != Some(&self.path) {
            return Err(UNSAFE.into());
        }
        #[cfg(windows)]
        {
            let name = path.file_name().and_then(|s| s.to_str()).ok_or(UNSAFE)?;
            self.handle.member_exists(name).map_err(|_| UNSAFE.into())
        }
        #[cfg(not(windows))]
        {
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(_) => return Err(UNSAFE.into()),
            };
            crate::plugin::data_contract::require_file(&meta).map_err(|_| UNSAFE)?;
            #[cfg(unix)]
            if !owner(&meta) {
                return Err(UNSAFE.into());
            }
            Ok(true)
        }
    }

    pub(crate) fn create_file(&self, path: &Path) -> Result<File> {
        if self.member(path)? {
            return Err(UNSAFE.into());
        }
        let mut open = OpenOptions::new();
        open.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        let file = open.open(path).map_err(|_| UNSAFE)?;
        if !self.member(path)? {
            return Err(UNSAFE.into());
        }
        #[cfg(unix)]
        same(&file, path)?;
        Ok(file)
    }

    pub(crate) fn family(&self, complete: bool) -> Result<bool> {
        let primary = self.member(&self.path.join(DATABASE))?;
        for name in &MEMBERS[1..] {
            if self.member(&self.path.join(name))? && complete && !primary {
                return Err(UNSAFE.into());
            }
        }
        Ok(primary)
    }
}

pub(crate) struct Pinned {
    #[cfg(windows)]
    handle: PrivateSqlite,
    #[cfg(unix)]
    handle: File,
    #[cfg(unix)]
    path: PathBuf,
}

impl Pinned {
    /// Never create a missing source when validating the family being replaced.
    pub(crate) fn existing(path: &Path) -> Result<Self> {
        #[cfg(windows)]
        let handle = PrivateSqlite::open(path, false).map_err(|_| UNSAFE)?;
        #[cfg(unix)]
        let handle = crate::plugin::data_contract::open_regular(path).map_err(|_| UNSAFE)?;
        let result = Self {
            #[cfg(any(windows, unix))]
            handle,
            #[cfg(unix)]
            path: path.into(),
        };
        result.verify()?;
        Ok(result)
    }
    pub(crate) fn verify(&self) -> Result<()> {
        #[cfg(windows)]
        self.handle.verify().map_err(|_| UNSAFE)?;
        #[cfg(unix)]
        same(&self.handle, &self.path)?;
        Ok(())
    }
}
