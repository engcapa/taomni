//! The archive never supplies a filesystem name. Last-component checks are
//! done on the opened handle as well; unknown files in a stage are preserved.
use super::*;
use std::io::{Read, Write};
pub(super) const OWNER: &str = ".restore-owner-v1";
pub(super) fn read(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, BrowserError> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    } // FILE_FLAG_OPEN_REPARSE_POINT
    let file = match options.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(bad("browser-restore-file")),
    };
    let m = file.metadata().map_err(|_| bad("browser-restore-file"))?;
    if !m.is_file() || crate::plugin::data_contract::is_link(&m) || m.len() > limit as u64 {
        return Err(bad("browser-restore-file"));
    }
    let mut result = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut result)
        .map_err(|_| bad("browser-restore-file"))?;
    if result.len() > limit {
        return Err(bad("browser-restore-file"));
    }
    Ok(Some(result))
}
pub(super) fn sync_dir(dir: &Path) -> Result<(), BrowserError> {
    #[cfg(unix)]
    {
        fs::File::open(dir)
            .and_then(|f| f.sync_all())
            .map_err(|_| bad("browser-restore-sync"))?;
    }
    let _ = dir;
    Ok(())
}
pub(super) fn new_file(path: &Path, data: &[u8]) -> Result<(), BrowserError> {
    let parent = path.parent().ok_or_else(|| bad("browser-restore-file"))?;
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| bad("browser-restore-file"))?;
    temp.write_all(data)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| bad("browser-restore-file"))?;
    temp.persist_noclobber(path)
        .map_err(|_| bad("browser-restore-file"))?;
    sync_dir(parent)
}
pub(super) fn remove_file(path: &Path) -> Result<(), BrowserError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(bad("browser-restore-cleanup")),
    }
}
fn table_file(s: &str, base: &str) -> bool {
    s == base
        || s.strip_prefix(base)
            .is_some_and(|x| matches!(x, "-journal" | "-wal" | "-shm"))
}
/// Remove only application-created scratch files. An unrecognized entry
/// blocks the operation; no symlinks or user-completed downloads are removed.
fn scratch_entries(
    dir: &Path,
    kind: &str,
    out: &mut Vec<(std::path::PathBuf, bool)>,
) -> Result<(), BrowserError> {
    for entry in fs::read_dir(dir).map_err(|_| bad("browser-restore-stage"))? {
        let e = entry.map_err(|_| bad("browser-restore-stage"))?;
        let p = e.path();
        let m = fs::symlink_metadata(&p).map_err(|_| bad("browser-restore-stage"))?;
        let name = e.file_name();
        let n = name
            .to_str()
            .ok_or_else(|| bad("browser-restore-unowned"))?;
        if crate::plugin::data_contract::is_link(&m) {
            return Err(bad("browser-restore-unowned"));
        }
        if m.is_dir() && kind == "root" && matches!(n, "private" | "sites") {
            scratch_entries(&p, n, out)?;
            out.push((p, true));
        } else if m.is_file()
            && ((kind == "root" && (table_file(n, "settings.sqlite") || n == OWNER))
                || (kind == "private" && (n == "key" || table_file(n, "browsing.sqlite"))))
        {
            out.push((p, false));
        } else {
            return Err(bad("browser-restore-unowned"));
        }
    }
    Ok(())
}
pub(super) fn prepare_stage(
    paths: &ProfilePaths,
    stage: &Path,
    marker: &[u8],
) -> Result<(), BrowserError> {
    let parent = stage.parent().ok_or_else(|| bad("browser-restore-stage"))?;
    super::super::paths::ensure_beneath(&paths.data, parent, true)?;
    if super::super::paths::ensure_beneath(&paths.data, stage, false)? {
        let found = read(&stage.join(OWNER), 96)?;
        let mut entries = vec![];
        scratch_entries(stage, "root", &mut entries)?;
        if found.as_deref() != Some(marker) && (!entries.is_empty() || found.is_some()) {
            return Err(bad("browser-restore-unowned"));
        }
        entries.sort_by_key(|(p, _)| p.file_name().is_some_and(|n| n == OWNER)); // ownership survives interrupted cleanup
        for (p, dir) in entries {
            if dir {
                fs::remove_dir(&p).map_err(|_| bad("browser-restore-stage"))?
            } else {
                remove_file(&p)?
            }
        }
    } else {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(stage)
            .map_err(|_| bad("browser-restore-stage"))?;
    }
    new_file(&stage.join(OWNER), marker)
}

pub(super) fn publish_dir(from: &Path, to: &Path) -> Result<(), BrowserError> {
    // Atomic no-replace, not a metadata check followed by a replacing rename.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let a = CString::new(from.as_os_str().as_bytes())
            .map_err(|_| bad("browser-restore-publish"))?;
        let b =
            CString::new(to.as_os_str().as_bytes()).map_err(|_| bad("browser-restore-publish"))?;
        #[cfg(target_os = "linux")]
        let r = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        let r = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) };
        if r != 0 {
            return Err(bad("browser-restore-publish"));
        }
        return Ok(());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileW(existing: *const u16, new_name: *const u16) -> i32;
        }
        let a: Vec<_> = from.as_os_str().encode_wide().chain(Some(0)).collect();
        let b: Vec<_> = to.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileW(a.as_ptr(), b.as_ptr()) } == 0 {
            return Err(bad("browser-restore-publish"));
        }
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err(bad("browser-restore-platform"))
}
