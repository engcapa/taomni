//! Bounded, cancellable transcript reads. Only regular, unlinked files inside
//! the user-selected directory are opened; partial lines never move the cursor.
use std::fs::{File, Metadata};
use std::io::{self, BufRead};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn open_log(root: &Path, path: &Path) -> io::Result<File> {
    open_with_parents(root, path, |_| Ok(()))
}

// ACP binds the directory objects traversed by these exact descriptors.
// Transcript scans keep their original behavior and collect no identities.
pub(super) fn open_with_parents(
    root: &Path,
    path: &Path,
    visit: impl FnMut(&File) -> io::Result<()>,
) -> io::Result<File> {
    let relative = path.strip_prefix(root).map_err(io::Error::other)?;
    if path.canonicalize()? != path {
        return Err(io::Error::other("linked log path"));
    }
    #[cfg(unix)]
    let file = {
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;
        let mut visit = visit;
        let mut current = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(root)?;
        let mut components = relative.components().peekable();
        while let Some(std::path::Component::Normal(component)) = components.next() {
            visit(&current)?;
            let name = std::ffi::CString::new(component.as_bytes())?;
            let flags = libc::O_RDONLY
                | libc::O_NOFOLLOW
                | libc::O_NONBLOCK
                | libc::O_CLOEXEC
                | if components.peek().is_some() {
                    libc::O_DIRECTORY
                } else {
                    0
                };
            // Every component is a normal relative name, anchored to the
            // already opened parent, with kernel-enforced no-follow.
            let fd = unsafe { libc::openat(current.as_raw_fd(), name.as_ptr(), flags) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            current = unsafe { File::from_raw_fd(fd) };
        }
        current
    };
    #[cfg(not(unix))]
    let file = {
        let _ = (relative, visit);
        File::open(path)?
    };
    let meta = file.metadata()?;
    if !meta.is_file() || !single_link(&meta) || path.canonicalize()? != path {
        return Err(io::Error::other("non-regular or linked log"));
    }
    Ok(file)
}

pub(super) fn single_link(meta: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.nlink() == 1
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

pub(super) enum ScanLine {
    Complete { len: u64, oversized: bool },
    Partial,
    Eof,
    Cancelled,
}

pub(super) fn read_line(
    reader: &mut impl BufRead,
    out: &mut Vec<u8>,
    limit: usize,
    cancel: &AtomicBool,
) -> io::Result<ScanLine> {
    out.clear();
    let mut len = 0u64;
    let mut oversized = false;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(ScanLine::Cancelled);
        }
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok(if len == 0 {
                ScanLine::Eof
            } else {
                ScanLine::Partial
            });
        }
        let newline = bytes.iter().position(|&byte| byte == b'\n');
        let used = newline.map_or(bytes.len(), |index| index + 1);
        let data_len = used - usize::from(newline.is_some());
        if !oversized && out.len().saturating_add(data_len) <= limit {
            out.extend_from_slice(&bytes[..data_len]);
        } else {
            oversized = true;
            out.clear();
        }
        len = len.saturating_add(used as u64);
        reader.consume(used);
        if newline.is_some() {
            return Ok(ScanLine::Complete { len, oversized });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_reads_preserve_complete_oversized_and_partial_boundaries() {
        let mut data = std::io::BufReader::with_capacity(3, &b"0123456789\nok\ntail"[..]);
        let cancel = AtomicBool::new(false);
        let mut buffer = Vec::new();
        assert!(matches!(
            read_line(&mut data, &mut buffer, 4, &cancel).unwrap(),
            ScanLine::Complete {
                len: 11,
                oversized: true
            }
        ));
        assert!(buffer.is_empty());
        assert!(matches!(
            read_line(&mut data, &mut buffer, 4, &cancel).unwrap(),
            ScanLine::Complete {
                len: 3,
                oversized: false
            }
        ));
        assert_eq!(buffer, b"ok");
        assert!(matches!(
            read_line(&mut data, &mut buffer, 4, &cancel).unwrap(),
            ScanLine::Partial
        ));
        cancel.store(true, Ordering::Release);
        assert!(matches!(
            read_line(&mut data, &mut buffer, 4, &cancel).unwrap(),
            ScanLine::Cancelled
        ));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_logs_and_non_regular_files_without_reading_them() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let real = root.join("real.jsonl");
        std::fs::write(&real, b"fixture").unwrap();
        assert!(open_log(&root, &real).is_ok());
        let linked = root.join("linked.jsonl");
        std::fs::hard_link(&real, &linked).unwrap();
        assert!(open_log(&root, &real).is_err());
        std::os::unix::fs::symlink(&real, root.join("symbolic.jsonl")).unwrap();
        assert!(open_log(&root, &root.join("symbolic.jsonl")).is_err());
        assert!(open_log(&root, &root).is_err());
    }
}
