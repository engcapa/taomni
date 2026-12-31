//! Read-only macOS companion checks. Signature and Gatekeeper decisions are
//! made by the platform and are not inferred from local file metadata.
#[cfg(target_os = "macos")]
use super::{File, Identity, directory_id, file_identity, picker_input};
use super::{MAX, Result, unavailable};
#[cfg(target_os = "macos")]
use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
use std::path::Path;

#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Default))]
pub(super) struct Bundle {
    directories: Vec<(u64, u64, i64, i64, u32, u32)>,
    pub(super) temporary: bool,
}

fn app_directory(path: &Path) -> Result<&Path> {
    if !path.is_absolute() || !path.ends_with("Contents/MacOS/taomni-cli") {
        return Err(unavailable());
    }
    let app = path.ancestors().nth(3).ok_or_else(unavailable)?;
    if app.extension().and_then(|s| s.to_str()) != Some("app") {
        return Err(unavailable());
    }
    Ok(app)
}

fn temporary(path: &Path, local: bool, noexec: bool, readonly: bool) -> Result<bool> {
    if !local || noexec {
        return Err(unavailable());
    }
    Ok(readonly || path.iter().any(|v| v == "AppTranslocation"))
}

fn permitted(mode: u32, owner: u32, uid: u32, file: Option<(u64, u64)>) -> bool {
    if (owner != uid && owner != 0) || mode & 0o022 != 0 {
        return false;
    }
    match file {
        Some((size, links)) => {
            mode & 0o6000 == 0 && mode & 0o111 != 0 && links == 1 && (1..=MAX).contains(&size)
        }
        None => true,
    }
}

#[cfg(target_os = "macos")]
fn media(path: &Path, file: &File) -> Result<bool> {
    let mut fs = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor stays open and fstatfs initializes the
    // structure on success. Do not treat an unknown volume as persistent.
    if unsafe { libc::fstatfs(file.as_raw_fd(), fs.as_mut_ptr()) } != 0 {
        return Err(unavailable());
    }
    let flags = unsafe { fs.assume_init() }.f_flags;
    temporary(
        path,
        flags & libc::MNT_LOCAL as u32 != 0,
        flags & libc::MNT_NOEXEC as u32 != 0,
        flags & libc::MNT_RDONLY as u32 != 0,
    )
}

#[cfg(target_os = "macos")]
pub(super) fn stamp(path: &Path, file: &File) -> Result<Identity> {
    let root = app_directory(path)?;
    let parent = path.parent().ok_or_else(unavailable)?;
    let meta = file.metadata().map_err(|_| unavailable())?;
    // SAFETY: geteuid only reads the process effective user.
    let uid = unsafe { libc::geteuid() };
    if !meta.is_file()
        || !permitted(
            meta.mode(),
            meta.uid(),
            uid,
            Some((meta.len(), meta.nlink())),
        )
    {
        return Err(unavailable());
    }
    let mut directories = Vec::with_capacity(3);
    for dir in [root, parent.parent().ok_or_else(unavailable)?, parent] {
        let info = dir.symlink_metadata().map_err(|_| unavailable())?;
        if !info.is_dir()
            || info.dev() != meta.dev()
            || !permitted(info.mode(), info.uid(), uid, None)
        {
            return Err(unavailable());
        }
        directories.push((
            info.dev(),
            info.ino(),
            info.ctime(),
            info.ctime_nsec(),
            info.mode(),
            info.uid(),
        ));
    }
    Ok(Identity {
        parent: directory_id(parent).map_err(|_| unavailable())?,
        object: file_identity(file).map_err(|_| unavailable())?,
        modified: meta.modified().map_err(|_| unavailable())?,
        changed: meta
            .ctime()
            .checked_mul(1_000_000_000)
            .and_then(|t| t.checked_add(meta.ctime_nsec()))
            .ok_or_else(unavailable)?,
        size: meta.len(),
        bundle: Bundle {
            directories,
            temporary: media(path, file)?,
        },
    })
}

#[cfg(target_os = "macos")]
pub(super) fn open(path: &Path) -> Result<(picker_input::Input, Identity)> {
    let root = app_directory(path)?;
    // open_log underneath picker_input resolves each normal component
    // relative to a held directory with O_NOFOLLOW and forbids aliases.
    let held = picker_input::input(root, path).map_err(|_| unavailable())?;
    let id = stamp(path, &held.file)?;
    let fresh = picker_input::input(root, path).map_err(|_| unavailable())?;
    if stamp(path, &fresh.file)? != id {
        return Err(unavailable());
    }
    Ok((held, id))
}

#[cfg(test)]
#[path = "cli_macos_tests.rs"]
mod tests;
