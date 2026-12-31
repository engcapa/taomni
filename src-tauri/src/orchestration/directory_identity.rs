//! Local directory object identity shared by project and usage operations.
use std::path::Path;

#[cfg(unix)]
pub(super) fn directory_id(path: &Path) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = path
        .symlink_metadata()
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
    if !meta.is_dir() {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
    }
    Ok(format!("{}:{}", meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub(super) fn directory_id(path: &Path) -> std::io::Result<String> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0200_0000 | 0x0020_0000)
        .open(path)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
    directory_handle_id(&file)
}

#[cfg(unix)]
pub(super) fn directory_handle_id(file: &std::fs::File) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    if !meta.is_dir() {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(format!("{}:{}", meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub(super) fn directory_handle_id(file: &std::fs::File) -> std::io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: the owned directory handle remains open until the call has
    // initialized its output. Do not accept a reparse point as identity.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
    }
    let info = unsafe { info.assume_init() };
    if info.dwFileAttributes & 0x410 != 0x10 {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
    }
    Ok(format!(
        "{}:{}:{}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}

#[cfg(not(any(windows, unix)))]
pub(super) fn directory_id(_: &Path) -> std::io::Result<String> {
    Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
}
