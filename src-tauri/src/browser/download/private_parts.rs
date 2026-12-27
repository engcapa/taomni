//! Crash cleanup for private downloads. The only durable reference is an
//! authenticated, session-local receipt for a task's opaque partial filename
//! in one physical directory. Never store a URL, final name or finished path.
use super::{
    publish::{self, DirIdentity},
    state::TaskRecord,
};
use crate::{
    browser::{crypto, model::BrowserError, paths},
    runtime::paths::ProfilePaths,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub(super) mod marker;
const AREA: &str = "partial-receipts";
const LIMIT: u64 = 16 * 1024;
fn fail() -> BrowserError {
    BrowserError::storage("private-partial-cleanup")
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    task: String,
    parent: DirIdentity,
    device: u64,
    file: u64,
    stamp: String,
}
fn physical(f: &File) -> Result<(u64, u64), BrowserError> {
    let m = f.metadata().map_err(|_| fail())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((m.dev(), m.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let _ = m;
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // SAFETY: live file handle and adequately sized writable storage.
        if unsafe { GetFileInformationByHandle(f.as_raw_handle().cast(), info.as_mut_ptr()) } == 0 {
            return Err(fail());
        }
        let info = unsafe { info.assume_init() };
        let id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        if id == 0 {
            return Err(fail());
        }
        Ok((u64::from(info.dwVolumeSerialNumber), id))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = m;
        Err(fail())
    }
}
fn name(task: &str, parent: &DirIdentity) -> Result<String, BrowserError> {
    if uuid::Uuid::parse_str(task)
        .map(|u| u.to_string())
        .ok()
        .as_deref()
        != Some(task)
    {
        return Err(fail());
    }
    Ok(format!(
        "{task}-{:016x}-{:016x}.partref",
        parent.dev.ok_or_else(fail)?,
        parent.ino.ok_or_else(fail)?
    ))
}
fn context(paths: &ProfilePaths, name: &str) -> Result<String, BrowserError> {
    if !paths.private_browser() {
        return Err(fail());
    }
    let session = paths
        .browser_partition
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|v| v.to_str())
        .ok_or_else(fail)?;
    Ok(format!("private-partial:v1:{session}:{name}"))
}
fn receipt_path(
    paths: &ProfilePaths,
    task: &str,
    parent: &DirIdentity,
) -> Result<PathBuf, BrowserError> {
    Ok(paths::private_dir(paths)
        .join(AREA)
        .join(name(task, parent)?))
}
fn read(paths: &ProfilePaths, path: &Path) -> Result<Option<Receipt>, BrowserError> {
    let containing = path.parent().ok_or_else(fail)?;
    if !paths::ensure_beneath(&paths.data, containing, false)? {
        return Ok(None);
    }
    let m = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(fail()),
    };
    if !m.is_file() || crate::plugin::data_contract::is_link(&m) || m.len() > LIMIT {
        return Err(fail());
    }
    let file = crate::plugin::data_contract::open_regular(path).map_err(|_| fail())?;
    let mut buf = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut buf)
        .map_err(|_| fail())?;
    if buf.len() as u64 > LIMIT {
        return Err(fail());
    }
    let n = path.file_name().and_then(|n| n.to_str()).ok_or_else(fail)?;
    let bytes = crypto::open_bytes(paths, &context(paths, n)?, &buf)?;
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| fail())?;
    if name(&receipt.task, &receipt.parent)? != n {
        return Err(fail());
    }
    Ok(Some(receipt))
}
fn options() -> OpenOptions {
    let mut o = OpenOptions::new();
    o.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x0020_0000);
    }
    o
}
pub(super) fn allocate(
    paths: &ProfilePaths,
    task: &str,
    parent: &DirIdentity,
) -> Result<File, BrowserError> {
    let dir = publish::verify_dir_identity(parent)?;
    let n = name(task, parent)?;
    let path = publish::partial_path_for(&dir, task);
    let refs = paths::ensure_private_dir(paths, Some(AREA))?;
    let f = options().create_new(true).open(&path).map_err(|_| fail())?;
    // No user content may be written until this identity has been saved.
    let persist = (|| {
        publish::owned_regular(&f)?;
        let (device, file) = physical(&f)?;
        let stamp = marker::ensure(&f, &path)?;
        let data = serde_json::to_vec(&Receipt {
            task: task.into(),
            parent: parent.clone(),
            device,
            file,
            stamp,
        })
        .map_err(|_| fail())?;
        let sealed = crypto::seal_bytes(paths, &context(paths, &n)?, &data)?;
        publish::write_private_atomic(&refs, &n, &sealed)
    })();
    if let Err(e) = persist {
        if super::provenance::same_file(&f, &path) {
            let _ = fs::remove_file(path);
        }
        return Err(e);
    }
    Ok(f)
}
pub(super) fn attest(
    paths: &ProfilePaths,
    task: &str,
    parent: &DirIdentity,
    file: &File,
) -> Result<(), BrowserError> {
    if !paths.private_browser() {
        return Ok(());
    }
    let r = read(paths, &receipt_path(paths, task, parent)?)?.ok_or_else(fail)?;
    publish::owned_regular(file)?;
    if &r.parent != parent
        || r.task != task
        || physical(file)? != (r.device, r.file)
        || marker::get(
            file,
            &publish::partial_path_for(Path::new(&parent.canonical), task),
        )?
        .as_deref()
            != Some(r.stamp.as_str())
    {
        return Err(fail());
    }
    Ok(())
}
pub(super) fn open(
    paths: &ProfilePaths,
    r: &TaskRecord,
    parent: &Path,
    offset: Option<u64>,
) -> Result<tokio::fs::File, BrowserError> {
    if !paths.private_browser() {
        return match offset {
            Some(n) => publish::open_partial_append(&r.partial_path, parent, &r.id, n),
            None => publish::open_partial_fresh(&r.partial_path, parent, &r.id),
        };
    }
    let dir = r.dir_identity.as_ref().ok_or_else(fail)?;
    if publish::verify_dir_identity(dir)? != parent
        || r.partial_path != publish::partial_path_for(parent, &r.id)
    {
        return Err(fail());
    }
    let mut file = match options().open(&r.partial_path) {
        Ok(f) => {
            attest(paths, &r.id, dir, &f)?;
            f
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && offset.is_none() => {
            allocate(paths, &r.id, dir)?
        }
        Err(_) => return Err(fail()),
    };
    if let Some(offset) = offset {
        if file.metadata().map_err(|_| fail())?.len() != offset {
            return Err(fail());
        }
        file.seek(SeekFrom::End(0)).map_err(|_| fail())?;
    } else {
        file.set_len(0).map_err(|_| fail())?;
    }
    Ok(tokio::fs::File::from_std(file))
}
/// A replaced external file or moved directory is not ours. Unavailable
/// media / I/O failures leave the sealed receipt for a later retry.
fn remove_owned(r: &Receipt) -> Result<bool, BrowserError> {
    let directory = Path::new(&r.parent.canonical);
    match fs::symlink_metadata(directory) {
        Err(_) => return Err(fail()),
        Ok(m) if !m.is_dir() || crate::plugin::data_contract::is_link(&m) => return Ok(false),
        _ => {}
    }
    if publish::verify_dir_identity(&r.parent).is_err() {
        return Err(fail());
    }
    let path = publish::partial_path_for(directory, &r.task);
    let meta = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(fail()),
    };
    if !meta.is_file() || crate::plugin::data_contract::is_link(&meta) {
        return Ok(false);
    }
    let f = options().open(&path).map_err(|_| fail())?;
    if physical(&f)? != (r.device, r.file)
        || marker::get(&f, &path)?.as_deref() != Some(r.stamp.as_str())
        || publish::owned_regular(&f).is_err()
        || !super::provenance::same_file(&f, &path)
    {
        return Ok(false);
    }
    fs::remove_file(path).map_err(|_| fail())?;
    Ok(true)
}
pub(super) fn remove(
    paths: &ProfilePaths,
    partial: &Path,
    parent: &Path,
    task: &str,
    dir: Option<&DirIdentity>,
) -> Result<bool, BrowserError> {
    if !paths.private_browser() {
        return publish::remove_partial(partial, parent, task);
    }
    let dir = dir.ok_or_else(fail)?;
    if Path::new(&dir.canonical) != parent || partial != publish::partial_path_for(parent, task) {
        return Err(fail());
    }
    let path = receipt_path(paths, task, dir)?;
    let Some(r) = read(paths, &path)? else {
        return Ok(false);
    };
    let removed = remove_owned(&r)?;
    fs::remove_file(path).map_err(|_| fail())?;
    Ok(removed)
}
pub(in crate::browser) fn sweep(paths: &ProfilePaths) -> Result<(), BrowserError> {
    let refs = paths::private_dir(paths).join(AREA);
    if !paths::ensure_beneath(&paths.data, &refs, false)? {
        return Ok(());
    }
    for (i, e) in fs::read_dir(&refs).map_err(|_| fail())?.enumerate() {
        if i > 100_000 {
            return Err(fail());
        }
        let path = e.map_err(|_| fail())?.path();
        // A crash rewriting a receipt can leave its own internal .tmp file.
        if path.extension().and_then(|x| x.to_str()) == Some("tmp") {
            continue;
        }
        let r = read(paths, &path)?.ok_or_else(fail)?;
        remove_owned(&r)?;
        fs::remove_file(path).map_err(|_| fail())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn private_receipts_remove_only_witnessed_partials_and_never_finished_or_replaced_files() {
        let scratch = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let mut paths = ProfilePaths::isolated(scratch.path());
        paths.browser_partition = Some(
            paths
                .data
                .join("browser/private-sessions/priv-00000000000000000000000000000001"),
        );
        let target = external.path().join("saved-by-user.html");
        let parent = publish::resolve_target(target.to_str().unwrap())
            .unwrap()
            .dir_identity;
        let create = |body: &[u8]| {
            let id = uuid::Uuid::new_v4().to_string();
            let mut f = allocate(&paths, &id, &parent).unwrap();
            f.write_all(body).unwrap();
            f.sync_all().unwrap();
            let part = publish::partial_path_for(Path::new(&parent.canonical), &id);
            (id, part)
        };
        let (id, owned) = create(b"discard after crash");
        let (_, completed) = create(b"finished bytes");
        fs::rename(completed, &target).unwrap();
        let (_, replaced) = create(b"stale");
        fs::remove_file(&replaced).unwrap();
        fs::write(&replaced, b"keep foreign inode").unwrap();
        let sealed = fs::read(receipt_path(&paths, &id, &parent).unwrap()).unwrap();
        for private in [
            target.to_string_lossy().as_ref(),
            parent.canonical.as_str(),
            "discard after crash",
            "saved-by-user.html",
        ] {
            assert!(
                !sealed
                    .windows(private.len())
                    .any(|w| w == private.as_bytes())
            );
        }
        sweep(&paths).unwrap();
        assert!(!owned.exists());
        assert_eq!(fs::read(&target).unwrap(), b"finished bytes");
        assert_eq!(fs::read(&replaced).unwrap(), b"keep foreign inode");
        assert!(!crate::browser::paths::browsing_db_path(&paths).exists());
        sweep(&paths).unwrap();
    }
    #[test]
    fn bad_receipt_cannot_select_an_external_file_and_missing_volume_is_retryable() {
        let scratch = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut paths = ProfilePaths::isolated(scratch.path());
        paths.browser_partition = Some(
            paths
                .data
                .join("browser/private-sessions/priv-00000000000000000000000000000002"),
        );
        let folder = outside.path().join("mount");
        fs::create_dir(&folder).unwrap();
        let dir = publish::resolve_target(folder.join("chosen.bin").to_str().unwrap())
            .unwrap()
            .dir_identity;
        let task = uuid::Uuid::new_v4().to_string();
        let mut file = allocate(&paths, &task, &dir).unwrap();
        file.write_all(b"test private contents").unwrap();
        drop(file);
        let part = publish::partial_path_for(&folder, &task);
        let ticket = receipt_path(&paths, &task, &dir).unwrap();
        let moved = outside.path().join("disconnected");
        fs::rename(&folder, &moved).unwrap();
        assert!(sweep(&paths).is_err());
        assert!(ticket.exists());
        fs::rename(&moved, &folder).unwrap();
        let sealed = fs::read(&ticket).unwrap();
        fs::write(&ticket, b"not a valid sealed receipt").unwrap();
        assert!(sweep(&paths).is_err());
        assert_eq!(fs::read(&part).unwrap(), b"test private contents");
        fs::write(ticket, sealed).unwrap();
        sweep(&paths).unwrap();
        assert!(!part.exists());
    }
}
