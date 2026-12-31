//! Root-relative access. Unix walks pinned directory descriptors with no-follow
//! openat, so replacing a checked directory with a symlink cannot escape it.
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
mod directory;

pub(crate) fn io_error(operation: &str, error: io::Error) -> String {
    let kind = match error.kind() {
        io::ErrorKind::NotFound => "not_found",
        _ => "permission",
    };
    format!("{kind}: {operation}: {error}")
}

pub(super) fn absolute(path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err("permission: Viewer paths must be absolute".into());
    }
    path.canonicalize()
        .map_err(|error| io_error("resolve path", error))
}

pub(crate) fn display(path: &Path) -> String {
    let value = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = value.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
    }
    value.into_owned()
}

pub(crate) fn safe_relative(value: &str) -> Result<PathBuf, String> {
    if value.is_empty() || value.contains(['\\', ':', '\0']) || value.chars().any(char::is_control)
    {
        return Err("permission: Expected a safe relative path".into());
    }
    let path = Path::new(value);
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return Err("permission: Relative paths cannot traverse or specify a root".into());
    }
    Ok(path.to_path_buf())
}

pub(crate) fn file_name(value: &str) -> Result<&str, String> {
    let path = safe_relative(value)?;
    if value == "." || path.components().count() != 1 || value.contains('/') {
        return Err("permission: Expected a single file name".into());
    }
    Ok(value)
}

#[derive(Debug)]
pub(crate) struct ScopedRoot {
    pub path: PathBuf,
    directory: File,
}

/// Metadata snapshot for a single named regular file. Identity fields are
/// internal-only, used to reject replacement/changes before disclosure.
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScopedRegularFileStat {
    device: u64,
    inode: u64,
    mode: u32,
    size: u64,
    modified_seconds: i64,
    modified_nanos: i64,
    changed_seconds: i64,
    changed_nanos: i64,
}

#[cfg(unix)]
impl ScopedRegularFileStat {
    pub(crate) fn same_file_as(&self, other: &Self) -> bool {
        self.device == other.device && self.inode == other.inode
    }

    pub(crate) fn size_bytes(&self) -> u64 {
        self.size
    }
    pub(crate) fn modified_at_unix_ms(&self) -> i128 {
        i128::from(self.modified_seconds) * 1000 + i128::from(self.modified_nanos) / 1_000_000
    }
}

impl ScopedRoot {
    /// Pin an already-authorized absolute Unix root without canonicalizing
    /// through a replacement symlink. Every component must be a directory.
    #[cfg(unix)]
    pub(crate) fn new_exact_unix(path: &Path) -> Result<Self, String> {
        Self::new_checked_exact_unix(path, |_| true)
    }

    /// A metadata-only owner operation may require local filesystems for
    /// every pinned directory, starting at the root. No leaf is opened.
    #[cfg(unix)]
    pub(crate) fn new_checked_exact_unix(
        path: &Path,
        allowed: impl Fn(&File) -> bool,
    ) -> Result<Self, String> {
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
        let relative = path
            .strip_prefix("/")
            .map_err(|_| "permission: Expected an absolute scoped root")?;
        let mut directory = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open("/")
            .map_err(|error| io_error("open filesystem root", error))?;
        if !allowed(&directory) {
            return Err("permission: Disallowed root".into());
        }
        if relative.as_os_str().is_empty() {
            return Err("permission: Worktree root cannot be the filesystem root".into());
        }
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err("permission: Unsafe scoped root component".into());
            };
            let name = std::ffi::CString::new(name.as_bytes())
                .map_err(|_| "permission: Invalid scoped root component")?;
            directory = open_at(&directory, &name, libc::O_RDONLY | libc::O_DIRECTORY, 0)
                .map_err(|error| io_error("pin scoped root", error))?;
            if !allowed(&directory) {
                return Err("permission: Disallowed directory".into());
            }
        }
        Ok(Self {
            path: path.to_owned(),
            directory,
        })
    }

    #[cfg(unix)]
    pub(crate) fn is_current_exact_unix(&self) -> Result<bool, String> {
        let current = Self::new_exact_unix(&self.path)?;
        self.matches_exact_directory_unix(current)
    }

    #[cfg(unix)]
    pub(crate) fn matches_exact_directory_unix(&self, current: Self) -> Result<bool, String> {
        let held = self
            .directory
            .try_clone()
            .and_then(same_file::Handle::from_file)
            .map_err(|error| io_error("identify open directory", error))?;
        let current = same_file::Handle::from_file(current.directory)
            .map_err(|error| io_error("identify current directory", error))?;
        Ok(held == current)
    }

    /// Pin the exact leaf's parent beneath an already opened root. Subsequent
    /// file and sidecar checks can use this same parent descriptor throughout.
    #[cfg(unix)]
    pub(crate) fn pin_parent_exact_unix(&self, relative: &str) -> Result<(Self, String), String> {
        let relative = safe_relative(relative)?;
        let (directory, leaf) = self.parent(&relative, false)?;
        let path = self.path.join(relative.parent().unwrap_or(Path::new("")));
        let leaf = leaf
            .into_string()
            .map_err(|_| "permission: invalid resource name")?;
        Ok((Self { path, directory }, leaf))
    }

    /// Inspect an exact leaf relative to the pinned parent without opening it;
    /// e.g. a FIFO, device, or symlink has no opportunity to run/open.
    #[cfg(unix)]
    pub(crate) fn stat_regular_leaf_exact_unix(
        &self,
        leaf: &str,
    ) -> Result<ScopedRegularFileStat, String> {
        self.inspect_regular_leaf(leaf, false)
    }

    #[cfg(unix)]
    pub(crate) fn stat_owned_leaf_exact_unix(
        &self,
        leaf: &str,
    ) -> Result<ScopedRegularFileStat, String> {
        self.inspect_regular_leaf(leaf, true)
    }

    #[cfg(unix)]
    fn inspect_regular_leaf(
        &self,
        leaf: &str,
        require_owner: bool,
    ) -> Result<ScopedRegularFileStat, String> {
        use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
        let name = std::ffi::CString::new(file_name(leaf)?)
            .map_err(|_| "permission: Invalid resource name")?;
        let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: the held directory fd and C string stay live during fstatat;
        // a zero return initializes stat. The leaf itself is never followed.
        let result = unsafe {
            libc::fstatat(
                self.directory.as_raw_fd(),
                name.as_ptr(),
                stat.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if result != 0 {
            return Err(io_error("stat scoped leaf", io::Error::last_os_error()));
        }
        let stat = unsafe { stat.assume_init() };
        let parent = self
            .directory
            .metadata()
            .map_err(|e| io_error("stat scoped parent", e))?;
        if stat.st_mode & libc::S_IFMT != libc::S_IFREG
            || stat.st_nlink != 1
            || stat.st_size < 0
            || stat.st_dev as u64 != parent.dev()
        {
            return Err("permission: Scoped leaf must be a single-link regular file on the parent filesystem".into());
        }
        // SAFETY: geteuid only queries our current effective uid.
        if require_owner && (stat.st_uid != unsafe { libc::geteuid() } || stat.st_mode & 0o022 != 0)
        {
            return Err("permission: Owner-controlled leaf required".into());
        }
        Ok(ScopedRegularFileStat {
            device: stat.st_dev as u64,
            inode: stat.st_ino as u64,
            mode: stat.st_mode as u32,
            size: stat.st_size as u64,
            modified_seconds: stat.st_mtime as i64,
            modified_nanos: stat.st_mtime_nsec as i64,
            changed_seconds: stat.st_ctime as i64,
            changed_nanos: stat.st_ctime_nsec as i64,
        })
    }

    #[cfg(unix)]
    pub(crate) fn stat_contains_device_exact_unix(
        &self,
        stat: &ScopedRegularFileStat,
    ) -> Result<bool, String> {
        use std::os::unix::fs::MetadataExt;
        Ok(self
            .directory
            .metadata()
            .map_err(|e| io_error("stat scoped root", e))?
            .dev()
            == stat.device)
    }

    /// Check absence relative to the held parent, without following symlinks.
    /// Only ENOENT is absence; inaccessible or malformed names fail closed.
    #[cfg(unix)]
    pub(crate) fn absent_leaf_exact_unix(&self, leaf: &str) -> Result<bool, String> {
        use std::os::fd::AsRawFd;
        let name = std::ffi::CString::new(file_name(leaf)?)
            .map_err(|_| "permission: Invalid resource name")?;
        let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
        let rc = unsafe {
            libc::fstatat(
                self.directory.as_raw_fd(),
                name.as_ptr(),
                stat.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if rc == 0 {
            return Ok(false);
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::NotFound {
            Ok(true)
        } else {
            Err(io_error("check scoped resource absence", err))
        }
    }

    pub fn new(path: &Path) -> Result<Self, String> {
        let path = path
            .canonicalize()
            .map_err(|error| io_error("resolve root", error))?;
        if !path.is_dir() {
            return Err("permission: Root is not a directory".into());
        }
        #[cfg(unix)]
        let directory = {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&path)
                .map_err(|error| io_error("open root", error))?
        };
        #[cfg(windows)]
        let directory = {
            use std::os::windows::fs::OpenOptionsExt;
            // Pin each root for the session and deny directory deletion/rename.
            fs::OpenOptions::new()
                .read(true)
                .share_mode(1 | 2)
                .custom_flags(0x0200_0000 | 0x0020_0000)
                .open(&path)
                .map_err(|error| io_error("pin root directory", error))?
        };
        Ok(Self { path, directory })
    }

    pub fn open(&self, relative: &str) -> Result<File, String> {
        let relative = safe_relative(relative)?;
        #[cfg(unix)]
        let file = {
            let (parent, name) = self.parent(&relative, false)?;
            open_at(&parent, &name, libc::O_RDONLY | libc::O_NONBLOCK, 0)
                .map_err(|error| io_error("open scoped file", error))?
        };
        #[cfg(not(unix))]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            let _parents = self.pin_windows_parents(&relative, false)?;
            let target = self.checked(&relative)?;
            let file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(0x0020_0000)
                .open(&target)
                .map_err(|error| io_error("open scoped file", error))?;
            let rechecked = self.checked(&relative)?;
            let opened = same_file::Handle::from_file(
                file.try_clone()
                    .map_err(|error| io_error("clone file", error))?,
            )
            .map_err(|error| io_error("inspect scoped file", error))?;
            let current = same_file::Handle::from_path(&rechecked)
                .map_err(|error| io_error("inspect scoped path", error))?;
            if opened != current {
                return Err("permission: Scoped file changed while opening".into());
            }
            file
        };
        if !file
            .metadata()
            .map_err(|error| io_error("stat scoped file", error))?
            .is_file()
        {
            return Err("permission: Scoped resource is not a regular file".into());
        }
        Ok(file)
    }

    /// Create exclusively; callers can never overwrite a collision or symlink.
    pub fn create(&self, relative: &str) -> Result<File, io::Error> {
        let relative = safe_relative(relative).map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            let (parent, name) = self.parent(&relative, true).map_err(io::Error::other)?;
            open_at(
                &parent,
                &name,
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
                0o600,
            )
        }
        #[cfg(not(unix))]
        {
            let _parents = self
                .pin_windows_parents(&relative, true)
                .map_err(io::Error::other)?;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(self.path.join(relative))
        }
    }

    /// Publish a staged path exclusively while each platform pins its parents.
    pub fn rename_into(&self, source: &str, destination: &Self, target: &str) -> io::Result<()> {
        let source = safe_relative(source).map_err(io::Error::other)?;
        let target = safe_relative(target).map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let (source_parent, source_name) =
                self.parent(&source, false).map_err(io::Error::other)?;
            let (target_parent, target_name) = destination
                .parent(&target, false)
                .map_err(io::Error::other)?;
            crate::filebrowser::local_ops::rename_no_replace_at(
                source_parent.as_raw_fd(),
                &source_name,
                target_parent.as_raw_fd(),
                &target_name,
            )
        }
        #[cfg(windows)]
        {
            let _source = self
                .pin_windows_parents(&source, false)
                .map_err(io::Error::other)?;
            let _target = destination
                .pin_windows_parents(&target, false)
                .map_err(io::Error::other)?;
            let source = self.checked(&source).map_err(io::Error::other)?;
            crate::filebrowser::local_ops::rename_no_replace(
                &source,
                &destination.path.join(target),
            )
        }
    }

    /// Delete only a named, single-link, previously staged regular file
    /// from this same pinned private directory. Never ignore I/O errors.
    #[cfg(unix)]
    pub(crate) fn expire_staged_leaf_exact_unix(
        &self,
        name: &str,
        expected: &ScopedRegularFileStat,
    ) -> io::Result<()> {
        if !self.is_current_exact_unix().map_err(io::Error::other)?
            || self
                .stat_regular_leaf_exact_unix(name)
                .map_err(io::Error::other)?
                != *expected
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.unlink(name)?;
        self.sync_directory()?;
        if !self.is_current_exact_unix().map_err(io::Error::other)?
            || !self
                .absent_leaf_exact_unix(name)
                .map_err(io::Error::other)?
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub fn remove_created(&self, relative: &str) {
        let _ = self.unlink(relative);
    }

    pub(super) fn unlink(&self, relative: &str) -> io::Result<()> {
        let relative = safe_relative(relative).map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let (parent, name) = self.parent(&relative, false).map_err(io::Error::other)?;
            // Unlink the leaf inside the pinned parent without traversing it.
            if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            let _parents = self
                .pin_windows_parents(&relative, false)
                .map_err(io::Error::other)?;
            let path = self.checked(&relative).map_err(io::Error::other)?;
            fs::remove_file(path)
        }
    }

    pub(super) fn is_current(&self) -> Result<bool, String> {
        let held = self
            .directory
            .try_clone()
            .and_then(same_file::Handle::from_file)
            .map_err(|error| io_error("identify open directory", error))?;
        let current = same_file::Handle::from_path(&self.path)
            .map_err(|error| io_error("identify current directory", error))?;
        Ok(held == current)
    }

    pub(super) fn replace_sibling(&self, staged: &str, target: &str) -> io::Result<()> {
        let staged = file_name(staged).map_err(io::Error::other)?;
        let target = file_name(target).map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            use std::{ffi::CString, os::fd::AsRawFd};
            let staged = CString::new(staged)?;
            let target = CString::new(target)?;
            let directory = self.directory.as_raw_fd();
            // Both names resolve against the same opened directory even if an
            // unrelated process moves a parent directory during the commit.
            if unsafe { libc::renameat(directory, staged.as_ptr(), directory, target.as_ptr()) }
                != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        #[cfg(windows)]
        {
            fs::rename(self.path.join(staged), self.path.join(target))
        }
    }

    pub(super) fn sync_directory(&self) -> io::Result<()> {
        #[cfg(unix)]
        self.directory.sync_all()?;
        Ok(())
    }

    pub fn create_directory(&self, name: &str) -> Result<(), String> {
        let relative = safe_relative(name)?.join(".taomni-directory-probe");
        #[cfg(unix)]
        self.parent(&relative, true)?;
        #[cfg(windows)]
        self.pin_windows_parents(&relative, true)?;
        Ok(())
    }

    #[cfg(windows)]
    fn pin_windows_parents(&self, relative: &Path, create: bool) -> Result<Vec<File>, String> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        let mut pinned = vec![
            self.directory
                .try_clone()
                .map_err(|error| io_error("pin root", error))?,
        ];
        let mut current = self.path.clone();
        for component in relative.parent().unwrap_or(Path::new("")).components() {
            if component == Component::CurDir {
                continue;
            }
            current.push(component);
            if create {
                match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(io_error("create asset directory", error)),
                }
            }
            // No FILE_SHARE_DELETE: the validated directory cannot be swapped
            // for a junction/symlink between path validation and child open.
            let handle = fs::OpenOptions::new()
                .read(true)
                .share_mode(1 | 2)
                .custom_flags(0x0200_0000 | 0x0020_0000)
                .open(&current)
                .map_err(|error| io_error("pin scoped directory", error))?;
            let meta = handle
                .metadata()
                .map_err(|error| io_error("inspect pinned directory", error))?;
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                return Err("permission: Scoped directories cannot be reparse points".into());
            }
            self.checked(current.strip_prefix(&self.path).unwrap())?;
            pinned.push(handle);
        }
        Ok(pinned)
    }

    #[cfg(not(unix))]
    fn checked(&self, relative: &Path) -> Result<PathBuf, String> {
        let mut target = self.path.clone();
        for part in relative.components() {
            target.push(part);
            let meta =
                fs::symlink_metadata(&target).map_err(|error| io_error("inspect path", error))?;
            // Windows junctions/reparse points are not necessarily is_symlink.
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("permission: Reparse points are not allowed in scoped paths".into());
            }
        }
        let canonical = target
            .canonicalize()
            .map_err(|error| io_error("resolve resource", error))?;
        if !canonical.starts_with(&self.path) {
            return Err("permission: Resource escapes preview root".into());
        }
        Ok(canonical)
    }

    #[cfg(unix)]
    fn parent(&self, relative: &Path, create: bool) -> Result<(File, std::ffi::CString), String> {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;
        let mut current = self
            .directory
            .try_clone()
            .map_err(|error| io_error("clone root", error))?;
        for part in relative.parent().unwrap_or(Path::new("")).components() {
            if part == Component::CurDir {
                continue;
            }
            let name = std::ffi::CString::new(part.as_os_str().as_bytes()).unwrap();
            if create {
                // mkdirat's EEXIST is harmless: openat below still rejects links.
                let result = unsafe { libc::mkdirat(current.as_raw_fd(), name.as_ptr(), 0o700) };
                if result != 0 && io::Error::last_os_error().kind() != io::ErrorKind::AlreadyExists
                {
                    return Err(io_error(
                        "create asset directory",
                        io::Error::last_os_error(),
                    ));
                }
            }
            current = open_at(&current, &name, libc::O_RDONLY | libc::O_DIRECTORY, 0)
                .map_err(|error| io_error("open scoped directory", error))?;
        }
        let name = relative
            .file_name()
            .ok_or("permission: Missing resource name")?;
        let name = std::ffi::CString::new(name.as_bytes()).unwrap();
        Ok((current, name))
    }
}

#[cfg(unix)]
fn open_at(
    parent: &File,
    name: &std::ffi::CStr,
    flags: i32,
    mode: libc::mode_t,
) -> io::Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // Each descriptor owns exactly one successful openat result; O_NOFOLLOW
    // applies at every segment, O_NONBLOCK prevents FIFO resources blocking.
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            // openat is variadic: Darwin's u16 mode_t needs C integer
            // promotion. Passing it directly fails to compile on macOS.
            mode as libc::c_uint,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
