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
pub(super) fn change_time(file: &File) -> Result<i64> {
    use std::{
        ffi::c_void,
        os::windows::io::{AsRawHandle, RawHandle},
    };
    #[repr(C)]
    struct Basic {
        created: i64,
        accessed: i64,
        written: i64,
        changed: i64,
        attributes: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: RawHandle,
            class: i32,
            info: *mut c_void,
            bytes: u32,
        ) -> i32;
    }
    let mut info = std::mem::MaybeUninit::<Basic>::uninit();
    // SAFETY: this owned descriptor remains live for the synchronous
    // FileBasicInfo call and the output buffer has its exact ABI size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            0,
            info.as_mut_ptr().cast(),
            size_of::<Basic>() as u32,
        )
    };
    if ok == 0 {
        return Err(denied());
    }
    // SAFETY: the complete structure was initialized on success.
    let stamp = unsafe { info.assume_init() }.changed;
    (stamp > 0).then_some(stamp).ok_or_else(denied)
}

#[cfg(windows)]
pub(super) fn metadata_parent_pins(path: &Path) -> Result<Vec<File>> {
    parents(path, true)
}

#[cfg(windows)]
fn parents(path: &Path, require_local: bool) -> Result<Vec<File>> {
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
        let mut flags = 0x0200_0000 | 0x0020_0000; // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
        if require_local {
            let meta = dir.symlink_metadata().map_err(|_| denied())?;
            if !local_folder(meta.file_attributes()) {
                return Err(denied());
            }
            flags |= 0x0010_0000; // OPEN_NO_RECALL
        }
        let handle = std::fs::OpenOptions::new()
            .access_mode(0x80) // FILE_READ_ATTRIBUTES
            .share_mode(3) // no FILE_SHARE_DELETE
            .custom_flags(flags)
            .open(dir)
            .map_err(|_| denied())?;
        let attributes = handle.metadata().map_err(|_| denied())?.file_attributes();
        if attributes & 0x410 != 0x10 || (require_local && !local_folder(attributes)) {
            return Err(denied());
        }
        pins.push(handle);
    }
    Ok(pins)
}

#[cfg(windows)]
pub(super) fn input(_root: &Path, selected: &Path) -> Result<Input> {
    pinned_input(selected, None)
}

#[cfg(windows)]
pub(super) fn pinned_input(
    selected: &Path,
    local_only: Option<fn(u64, u32) -> bool>,
) -> Result<Input> {
    pinned(selected, local_only, false)
}

#[cfg(windows)]
fn pinned(
    selected: &Path,
    local_only: Option<fn(u64, u32) -> bool>,
    require_local: bool,
) -> Result<Input> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let pins = parents(selected.parent().ok_or_else(denied)?, require_local)?;
    let mut flags = 0x0020_0000; // FILE_FLAG_OPEN_REPARSE_POINT
    if let Some(eligible) = local_only {
        let meta = selected.symlink_metadata().map_err(|_| denied())?;
        if !meta.is_file() || !eligible(meta.len(), meta.file_attributes()) {
            return Err(denied());
        }
        flags |= 0x0010_0000; // FILE_FLAG_OPEN_NO_RECALL
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(flags)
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

// Keep ACP private path evidence separate from the ordinary picker.
// Do not publish these identities to the renderer or an external program.
#[cfg(any(windows, test))]
pub(super) fn local_folder(attributes: u32) -> bool {
    // DIRECTORY without REPARSE_POINT, OFFLINE, RECALL_ON_OPEN or RECALL_ON_DATA_ACCESS.
    attributes & (0x10 | 0x400 | 0x1000 | 0x40000 | 0x400000) == 0x10
}

#[cfg(windows)]
pub(super) fn local_project_input(
    root: &Path,
    selected: &Path,
    eligible: fn(u64, u32) -> bool,
) -> Result<(Input, Vec<String>)> {
    let relative = selected.strip_prefix(root).map_err(|_| denied())?;
    let count = relative.components().count();
    if count == 0
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(denied());
    }
    let input = pinned(selected, Some(eligible), true)?;
    // Strip the drive ancestors before the approved project. A single
    // relative filename has exactly one retained parent, the root itself.
    let offset = input._parents.len().checked_sub(count).ok_or_else(denied)?;
    let lineage = input._parents[offset..]
        .iter()
        .map(|file| super::directory_identity::directory_handle_id(file).map_err(|_| denied()))
        .collect::<Result<Vec<_>>>()?;
    Ok((input, lineage))
}

#[cfg(unix)]
pub(super) fn local_project_input(
    root: &Path,
    selected: &Path,
    _eligible: fn(u64, u32) -> bool,
) -> Result<(Input, Vec<String>)> {
    let mut lineage = Vec::new();
    let file = super::usage_scan_io::open_with_parents(root, selected, |folder| {
        project_volume(folder)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::PermissionDenied))?;
        lineage.push(super::directory_identity::directory_handle_id(folder)?);
        Ok(())
    })
    .map_err(|_| denied())?;
    project_volume(&file)?;
    Ok((Input { file }, lineage))
}

#[cfg(unix)]
fn project_volume(file: &File) -> Result<()> {
    #[cfg(target_os = "macos")]
    return local(file);
    #[cfg(target_os = "linux")]
    return local_descriptor(file);
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Err(denied())
}

#[cfg(not(any(unix, windows)))]
pub(super) fn local_project_input(
    _: &Path,
    _: &Path,
    _: fn(u64, u32) -> bool,
) -> Result<(Input, Vec<String>)> {
    Err(denied())
}

#[cfg(target_os = "macos")]
pub(super) fn local(file: &File) -> Result<()> {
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
    let _pins = parents(root, false)?;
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
