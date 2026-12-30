//! A native file choice is not a directory grant. Keep the verified input
//! handle alive through each read and reject linked or aliased paths.
#[cfg(windows)]
use super::local_document::file_identity;
use std::{
    fs::File,
    path::{Component, Path, PathBuf},
};

#[derive(Debug)]
pub(super) struct UnsafeInput;
type Result<T> = std::result::Result<T, UnsafeInput>;

fn denied() -> UnsafeInput {
    UnsafeInput
}

pub(super) struct Input {
    pub(super) file: File,
    #[cfg(windows)]
    _parents: Vec<File>,
}

pub(super) fn normal(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c))
        && !matches!(
            name.split('.')
                .next()
                .unwrap()
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "AUX"
                | "PRN"
                | "NUL"
                | "CONIN$"
                | "CONOUT$"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

#[cfg(windows)]
fn drive(path: &Path) -> Result<()> {
    use std::path::Prefix;
    use winapi::um::fileapi::GetDriveTypeW;
    let Some(Component::Prefix(p)) = path.components().next() else {
        return Err(denied());
    };
    let (Prefix::Disk(c) | Prefix::VerbatimDisk(c)) = p.kind() else {
        return Err(denied());
    };
    let volume = [c as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: volume is a terminated drive root and lives through the call.
    if !path.is_absolute() || unsafe { GetDriveTypeW(volume.as_ptr()) } != 3 {
        return Err(denied());
    }
    Ok(())
}

#[cfg(windows)]
fn parents(path: &Path) -> Result<Vec<File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    drive(path)?;
    let mut pins = Vec::new();
    for dir in path
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .skip(1)
    {
        let handle = std::fs::OpenOptions::new()
            .access_mode(0x80) // FILE_READ_ATTRIBUTES
            .share_mode(3) // no FILE_SHARE_DELETE
            .custom_flags(0x0200_0000 | 0x0020_0000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
            .open(dir)
            .map_err(|_| denied())?;
        if handle.metadata().map_err(|_| denied())?.file_attributes() & 0x410 != 0x10 {
            return Err(denied());
        }
        pins.push(handle);
    }
    Ok(pins)
}

#[cfg(windows)]
pub(super) fn input(_root: &Path, selected: &Path) -> Result<Input> {
    use std::os::windows::fs::OpenOptionsExt;
    let pins = parents(selected.parent().ok_or_else(denied)?)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x0020_0000)
        .open(selected)
        .map_err(|_| denied())?;
    file_identity(&file).map_err(|_| denied())?;
    Ok(Input {
        file,
        _parents: pins,
    })
}

#[cfg(unix)]
pub(super) fn input(root: &Path, selected: &Path) -> Result<Input> {
    let file =
        crate::orchestration::usage_scan_io::open_log(root, selected).map_err(|_| denied())?;
    #[cfg(target_os = "macos")]
    local(&file)?;
    Ok(Input { file })
}

#[cfg(target_os = "macos")]
fn local(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let mut fs = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor is owned, and only success initializes the output.
    if unsafe { libc::fstatfs(file.as_raw_fd(), fs.as_mut_ptr()) } != 0
        || unsafe { fs.assume_init() }.f_flags & libc::MNT_LOCAL as u32 == 0
    {
        return Err(denied());
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
pub(super) fn input(_: &Path, _: &Path) -> Result<Input> {
    Err(denied())
}

pub(super) fn normalized(path: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        drive(path)?;
        let value = path.to_str().ok_or_else(denied)?;
        return Ok(PathBuf::from(
            value.trim_start_matches(r"\\?\").replace('/', "\\"),
        ));
    }
    #[cfg(not(windows))]
    Ok(path.to_owned())
}

pub(super) fn validate_root(root: &Path, profile: &Path) -> Result<()> {
    if !root.is_absolute()
        || root.parent().is_none()
        || root.components().count() > 48
        || root
            .components()
            .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
    {
        return Err(denied());
    }
    #[cfg(windows)]
    let _pins = parents(root)?;
    let actual = root.canonicalize().map_err(|_| denied())?;
    let private = profile.canonicalize().map_err(|_| denied())?;
    let fold = |path: &Path| -> Result<PathBuf> {
        let path = normalized(path)?;
        Ok(PathBuf::from(
            path.to_str().ok_or_else(denied)?.to_lowercase(),
        ))
    };
    if normalized(&actual)? != normalized(root)?
        || fold(&actual)?.starts_with(fold(&private)?)
        || fold(&private)?.starts_with(fold(&actual)?)
        || !actual.is_dir()
    {
        return Err(denied());
    }
    #[cfg(target_os = "macos")]
    local(&File::open(root).map_err(|_| denied())?)?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn local_descriptor(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // The open descriptor outlives this call. Only a successful fstatfs
    // initializes the output. Unknown and network filesystems are refused.
    if unsafe { libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) } != 0 {
        return Err(denied());
    }
    let kind = unsafe { info.assume_init() }.f_type;
    if !matches!(
        kind,
        libc::EXT4_SUPER_MAGIC
            | libc::XFS_SUPER_MAGIC
            | libc::BTRFS_SUPER_MAGIC
            | libc::F2FS_SUPER_MAGIC
            | libc::TMPFS_MAGIC
            | libc::OVERLAYFS_SUPER_MAGIC
    ) {
        return Err(denied());
    }
    Ok(())
}
