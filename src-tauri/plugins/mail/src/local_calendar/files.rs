//! The Mail host derives every filename from its existing data root. A
//! missing calendar is empty on reads. Only an approved creation may make
//! its private directory and primary. No alternative data location.
use super::super::store::{Store, regular, unavailable};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use taomni_mail_api::local_calendar::{DATABASE, DIRECTORY};
use taomni_plugin_api::RpcError;
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::{
    PrivateSqlite, PrivateSqliteDirectory, create_sqlite_directory,
};

type Result<T> = std::result::Result<T, RpcError>;

pub(super) struct DeviceFile {
    pub path: PathBuf,
    #[cfg(unix)]
    held: Vec<(PathBuf, fs::File)>,
    #[cfg(windows)]
    root: PrivateSqliteDirectory,
    #[cfg(windows)]
    primary: PrivateSqlite,
}

fn members(folder: &Path) -> Result<bool> {
    let mut primary = false;
    let mut sidecar = false;
    for child in fs::read_dir(folder).map_err(|_| unavailable())? {
        let child = child.map_err(|_| unavailable())?;
        if !regular(&child.path())? {
            return Err(unavailable());
        }
        #[cfg(unix)]
        private(&child.path(), false)?;
        match child.file_name().to_str() {
            Some(DATABASE) if !primary => primary = true,
            Some("calendar.db-journal") if !sidecar => sidecar = true,
            _ => return Err(unavailable()),
        }
    }
    if !primary && sidecar {
        return Err(unavailable());
    }
    Ok(primary)
}

fn folder(root: &Path, create: bool) -> Result<Option<PathBuf>> {
    let dir = root.join(DIRECTORY);
    match dir.symlink_metadata() {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new()
                    .mode(0o700)
                    .create(&dir)
                    .map_err(|_| unavailable())?;
            }
            #[cfg(windows)]
            create_sqlite_directory(&dir).map_err(|_| unavailable())?;
            #[cfg(not(any(unix, windows)))]
            return Err(unavailable());
        }
        _ => return Err(unavailable()),
    }
    if !fs::read_dir(root)
        .map_err(|_| unavailable())?
        .any(|v| v.is_ok_and(|c| c.file_name() == DIRECTORY))
    {
        return Err(unavailable());
    }
    Ok(Some(dir))
}

#[cfg(unix)]
fn private(path: &Path, directory: bool) -> Result<fs::Metadata> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.symlink_metadata().map_err(|_| unavailable())?;
    // SAFETY: geteuid has no arguments or memory preconditions.
    if meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
        || if directory {
            !meta.is_dir()
        } else {
            !meta.is_file() || meta.nlink() != 1
        }
    {
        return Err(unavailable());
    }
    Ok(meta)
}

#[cfg(unix)]
fn local_disk(file: &fs::File) -> Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::fd::AsRawFd;
        let mut out = std::mem::MaybeUninit::<libc::statfs>::uninit();
        // SAFETY: the descriptor is live and the pointed-to statfs matches
        // the target platform. The result is read only on successful return.
        if unsafe { libc::fstatfs(file.as_raw_fd(), out.as_mut_ptr()) } != 0 {
            return Err(unavailable());
        }
        // SAFETY: the kernel initialized the entire result on success.
        let stat = unsafe { out.assume_init() };
        #[cfg(target_os = "linux")]
        // ext, XFS, Btrfs, F2FS. No network, FUSE or unknown backing.
        if matches!(
            stat.f_type as u32,
            0xef53 | 0x58465342 | 0x9123683e | 0xf2f52010
        ) {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        {
            let name = stat
                .f_fstypename
                .iter()
                .take_while(|v| **v != 0)
                .map(|v| *v as u8)
                .collect::<Vec<_>>();
            if stat.f_flags & libc::MNT_LOCAL as u32 != 0
                && matches!(name.as_slice(), b"apfs" | b"hfs")
            {
                return Ok(());
            }
        }
    }
    Err(unavailable())
}

#[cfg(unix)]
fn pin_directories(root: &Path) -> Result<Vec<(PathBuf, fs::File)>> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    if !root.is_absolute() || root.canonicalize().map_err(|_| unavailable())? != root {
        return Err(unavailable());
    }
    let mut held = Vec::new();
    for path in root.ancestors().take(4) {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| unavailable())?;
        let info = file.metadata().map_err(|_| unavailable())?;
        // SAFETY: geteuid does not access caller memory.
        if info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o022 != 0 {
            return Err(unavailable());
        }
        local_disk(&file)?;
        held.push((path.to_path_buf(), file));
    }
    if held.len() != 4 {
        return Err(unavailable());
    }
    Ok(held)
}

// Initialize an empty schema out of the backup inventory, as the normal
// Mail store does for first publication. No account or appointment is ever
// written to this temporary file. A lost first write can therefore leave
// only a missing calendar or a complete, valid empty one.
fn initialize(root: &Path, destination: &Path, check: &dyn Fn() -> Result<()>) -> Result<()> {
    use rusqlite::OpenFlags;
    check()?;
    let module = root.parent().ok_or_else(unavailable)?;
    let tmp = tempfile::NamedTempFile::new_in(module).map_err(|_| unavailable())?;
    let mut db = super::super::store::connect(tmp.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    super::configure(&db, true)?;
    super::super::store::apply_change(&mut db, check, |tx| super::database::schema(tx, true))?;
    db.close().map_err(|_| unavailable())?;
    tmp.as_file().sync_all().map_err(|_| unavailable())?;
    check()?;
    tmp.persist_noclobber(destination)
        .map_err(|_| unavailable())?;
    #[cfg(unix)]
    fs::File::open(destination.parent().ok_or_else(unavailable)?)
        .and_then(|d| d.sync_all())
        .map_err(|_| unavailable())?;
    Ok(())
}

impl DeviceFile {
    pub(super) fn open(
        store: &Store,
        create: bool,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<Option<Self>> {
        let root = store.data_root(false)?.ok_or_else(unavailable)?;
        #[cfg(unix)]
        let mut held = pin_directories(&root)?;
        #[cfg(windows)]
        let data = PrivateSqliteDirectory::open(&root).map_err(|_| unavailable())?;
        #[cfg(not(any(unix, windows)))]
        return Err(unavailable());
        check()?;
        let Some(dir) = folder(&root, create)? else {
            return Ok(None);
        };
        #[cfg(windows)]
        let _dir = PrivateSqliteDirectory::open(&dir).map_err(|_| unavailable())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            private(&dir, true)?;
            let child = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&dir)
                .map_err(|_| unavailable())?;
            local_disk(&child)?;
            held.push((dir.clone(), child));
        }
        let exists = members(&dir)?;
        if !exists && !create {
            return Ok(None);
        }
        let path = dir.join(DATABASE);
        if !exists {
            initialize(&root, &path, check)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&path)
                .map_err(|_| unavailable())?;
            held.push((path.clone(), file));
        }
        #[cfg(windows)]
        let primary = PrivateSqlite::open(&path, false).map_err(|_| unavailable())?;
        let size = path.symlink_metadata().map_err(|_| unavailable())?.len();
        if size == 0 || size > 32 * 1024 * 1024 {
            return Err(unavailable());
        }
        let file = Self {
            path,
            #[cfg(unix)]
            held,
            #[cfg(windows)]
            root: data,
            #[cfg(windows)]
            primary,
        };
        file.verify()?;
        Ok(Some(file))
    }
    pub(super) fn verify(&self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let mut volume = None;
            for (index, (path, file)) in self.held.iter().enumerate() {
                let before = file.metadata().map_err(|_| unavailable())?;
                let after = if index >= 4 {
                    private(path, index == 4)?
                } else {
                    let current = path.symlink_metadata().map_err(|_| unavailable())?;
                    if !current.is_dir() || current.mode() & 0o022 != 0 {
                        return Err(unavailable());
                    }
                    current
                };
                if before.dev() != after.dev()
                    || before.ino() != after.ino()
                    || before.uid() != after.uid()
                    || volume.is_some_and(|v| v != after.dev())
                {
                    return Err(unavailable());
                }
                volume = Some(after.dev());
            }
        }
        #[cfg(windows)]
        {
            self.root.verify().map_err(|_| unavailable())?;
            self.primary.verify().map_err(|_| unavailable())?;
        }
        if !members(self.path.parent().ok_or_else(unavailable)?)? {
            return Err(unavailable());
        }
        Ok(())
    }
}
