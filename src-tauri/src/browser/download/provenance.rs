//! Mark the verified, unpublished file. A filesystem that cannot retain its
//! platform's origin marker is not a successful publish.
use crate::browser::model::BrowserError;
use std::fs::File;
use std::path::Path;

fn failed() -> BrowserError {
    BrowserError::storage("download-origin-mark-failed")
}

pub(super) fn mark(
    file: &File,
    path: &Path,
    source_url: &str,
    digest: &str,
    timestamp_ms: u64,
) -> Result<(), BrowserError> {
    let _ = (path, source_url, digest, timestamp_ms);
    super::private_parts::marker::ensure(file, path)?;
    #[cfg(target_os = "linux")]
    {
        let source = url::Url::parse(source_url).map_err(|_| failed())?;
        if !matches!(source.scheme(), "http" | "https") || source.host().is_none() {
            return Err(failed());
        }
        // Never persist path, query, fragment or user info in public metadata.
        attribute(
            file,
            c"user.xdg.origin.url",
            &source.origin().ascii_serialization(),
        )?;
        attribute(file, c"user.taomni.sha256", digest)?;
        attribute(
            file,
            c"user.taomni.downloaded_at",
            &timestamp_ms.to_string(),
        )?;
        if let Some(host) = source.host_str() {
            attribute(file, c"user.taomni.origin.host", host)?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let quarantine = format!(
            "0081;{:x};Taomni;{}",
            timestamp_ms / 1000,
            uuid::Uuid::new_v4()
        );
        attribute(file, c"com.apple.quarantine", &quarantine)?;
    }
    #[cfg(windows)]
    {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        // ADS is inherited by the same-volume atomic rename. An unsupported
        // filesystem returns an error instead of silently publishing unmarked.
        let mut stream = path.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let mut zone = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .custom_flags(0x0020_0000)
            .open(&stream)
            .map_err(|_| failed())?;
        zone.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n")
            .and_then(|_| zone.sync_all())
            .map_err(|_| failed())?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    return Err(failed());
    file.sync_all().map_err(|_| failed())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn attribute(
    file: &File,
    name: &std::ffi::CStr,
    value: &str,
) -> Result<(), BrowserError> {
    use std::os::fd::AsRawFd;
    // SAFETY: the owned fd and both buffers remain live for the syscall.
    let result = unsafe {
        #[cfg(target_os = "linux")]
        {
            libc::fsetxattr(
                file.as_raw_fd(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            )
        }
        #[cfg(target_os = "macos")]
        {
            libc::fsetxattr(
                file.as_raw_fd(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            )
        }
    };
    if result == 0 { Ok(()) } else { Err(failed()) }
}

/// Verify that the pathname still denotes the very file we hashed/marked,
/// not another same-size regular file. Never follow a reparse point.
pub(super) fn same_file(file: &File, path: &Path) -> bool {
    let Ok(other) = crate::plugin::data_contract::open_regular(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |f: &File| f.metadata().map(|m| (m.dev(), m.ino(), m.len()));
        matches!((identity(file), identity(&other)), (Ok(a), Ok(b)) if a == b)
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let identity = |f: &File| {
            let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
            // SAFETY: output storage and the handle are live for this call.
            if unsafe { GetFileInformationByHandle(f.as_raw_handle().cast(), info.as_mut_ptr()) }
                == 0
            {
                return None;
            }
            let info = unsafe { info.assume_init() };
            (info.dwFileAttributes & 0x400 == 0).then_some((
                info.dwVolumeSerialNumber,
                info.nFileIndexHigh,
                info.nFileIndexLow,
            ))
        };
        matches!((identity(file), identity(&other)), (Some(a), Some(b)) if a == b)
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

/// A crash after verified bytes reached the final name is acknowledged only
/// if the OS provenance marker was also retained. Old unmarked user files are
/// never modified as a recovery shortcut.
pub(super) fn marked(path: &Path, source_url: &str, digest: &str) -> bool {
    let Ok(file) = crate::plugin::data_contract::open_regular(path) else {
        return false;
    };
    let _ = (&file, source_url, digest);
    #[cfg(target_os = "linux")]
    {
        let Ok(source) = url::Url::parse(source_url) else {
            return false;
        };
        read_attr(&file, c"user.xdg.origin.url").as_deref()
            == Some(source.origin().ascii_serialization().as_bytes())
            && read_attr(&file, c"user.taomni.sha256").as_deref() == Some(digest.as_bytes())
    }
    #[cfg(target_os = "macos")]
    {
        read_attr(&file, c"com.apple.quarantine").is_some_and(|bytes| bytes.starts_with(b"0081;"))
    }
    #[cfg(windows)]
    {
        use std::io::Read;
        let mut stream = path.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let Ok(zone) = File::open(stream) else {
            return false;
        };
        let mut text = String::new();
        zone.take(1024).read_to_string(&mut text).is_ok() && text.lines().any(|l| l == "ZoneId=3")
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn read_attr(file: &File, name: &std::ffi::CStr) -> Option<Vec<u8>> {
    use std::os::fd::AsRawFd;
    let mut data = vec![0u8; 1024];
    // SAFETY: fd, name and mutable output stay valid for the duration.
    let len = unsafe {
        #[cfg(target_os = "linux")]
        {
            libc::fgetxattr(
                file.as_raw_fd(),
                name.as_ptr(),
                data.as_mut_ptr().cast(),
                data.len(),
            )
        }
        #[cfg(target_os = "macos")]
        {
            libc::fgetxattr(
                file.as_raw_fd(),
                name.as_ptr(),
                data.as_mut_ptr().cast(),
                data.len(),
                0,
                0,
            )
        }
    };
    data.truncate(usize::try_from(len).ok()?);
    Some(data)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    #[test]
    fn origin_survives_rename_and_does_not_disclose_the_resource_or_query() {
        let dir = tempfile::tempdir().unwrap();
        let temporary = dir.path().join("pending");
        let file = File::create(&temporary).unwrap();
        mark(
            &file,
            &temporary,
            "https://example.test:8443/a?private=1#part",
            "digest",
            100,
        )
        .unwrap();
        let published = dir.path().join("published");
        std::fs::rename(&temporary, &published).unwrap();
        let target = File::open(published).unwrap();
        let mut bytes = [0u8; 96];
        // SAFETY: valid owned fd and mutable output buffer.
        let len = unsafe {
            libc::fgetxattr(
                target.as_raw_fd(),
                c"user.xdg.origin.url".as_ptr(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        };
        assert!(len > 0);
        assert_eq!(&bytes[..len as usize], b"https://example.test:8443");
        assert!(marked(
            &dir.path().join("published"),
            "https://example.test:8443/other",
            "digest"
        ));
        assert!(!marked(
            &dir.path().join("published"),
            "https://other.test/",
            "digest"
        ));
        let unmarked = dir.path().join("unmarked");
        File::create(&unmarked).unwrap();
        assert!(!same_file(&file, &unmarked));
        assert!(!marked(&unmarked, "https://example.test:8443", "digest"));
    }
}
