//! Mark the private copy beside the chosen destination before publishing.
//! A volume without the platform provenance mechanism cannot receive a file.
use super::{Path, Result};

#[cfg(windows)]
pub(super) fn mark(file: &Path, origin: &str) -> Result<()> {
    use std::{fs::OpenOptions, io::Write};
    let mut path = file.as_os_str().to_owned();
    path.push(":Zone.Identifier");
    let mut stream = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| "download-zone")?;
    write!(
        stream,
        "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={origin}/\r\n"
    )
    .and_then(|_| stream.sync_all())
    .map_err(|_| "download-zone")
}

#[cfg(unix)]
pub(super) fn mark(file: &Path, origin: &str) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(file.as_os_str().as_bytes()).map_err(|_| "download-zone")?;
    #[cfg(target_os = "macos")]
    let set = {
        let _ = origin;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "download-zone")?
            .as_secs();
        let value = format!("0081;{now:x};Taomni;{}", uuid::Uuid::new_v4());
        // SAFETY: the C strings and the counted UTF-8 value remain live.
        unsafe {
            libc::setxattr(
                path.as_ptr(),
                c"com.apple.quarantine".as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                libc::XATTR_NOFOLLOW | libc::XATTR_CREATE,
            )
        }
    };
    #[cfg(target_os = "linux")]
    // SAFETY: both names are NUL-terminated. Origin has been normalized to
    // scheme + authority and is borrowed only for the duration of the call.
    let set = unsafe {
        libc::lsetxattr(
            path.as_ptr(),
            c"user.xdg.origin.url".as_ptr(),
            origin.as_ptr().cast(),
            origin.len(),
            libc::XATTR_CREATE,
        )
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let set = -1;
    (set == 0).then_some(()).ok_or("download-zone")
}

#[cfg(not(any(unix, windows)))]
pub(super) fn mark(_: &Path, _: &str) -> Result<()> {
    Err("download-zone")
}
