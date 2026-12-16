//! Target validation, partial-file identity and atomic publication.
//!
//! A partial always lives next to its target as `.taomni-<task-id>.part`.
//! Publication re-checks the target directory and file identity, keeps the old
//! file in place until the last atomic step, and never clobbers a file the
//! user did not confirm.

use crate::browser::model::{BrowserError, ErrorCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_TARGET_CHARS: usize = 4096;
const MAX_FILE_NAME_BYTES: usize = 255;

fn invalid(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
}

fn storage(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StorageFailed, true).detail(detail)
}

fn overwrite_required(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::OverwriteRequired, true).detail(detail)
}

/// Identity of the directory that owns the target and the partial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DirIdentity {
    pub canonical: String,
    #[serde(default)]
    pub dev: Option<u64>,
    #[serde(default)]
    pub ino: Option<u64>,
}

/// Identity of the pre-existing target file the user confirmed overwriting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TargetIdentity {
    pub existed: bool,
    #[serde(default)]
    pub len: Option<u64>,
    #[serde(default)]
    pub mtime_ms: Option<u64>,
    #[serde(default)]
    pub dev: Option<u64>,
    #[serde(default)]
    pub ino: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedTarget {
    pub canonical_parent: PathBuf,
    pub file_name: String,
    pub target: PathBuf,
    pub dir_identity: DirIdentity,
    pub target_identity: TargetIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PartialInspection {
    pub exists: bool,
    pub len: u64,
}

fn file_identity(meta: &Metadata) -> (Option<u64>, Option<u64>) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (Some(meta.dev()), Some(meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        (None, None)
    }
}

fn mtime_ms(meta: &Metadata) -> Option<u64> {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
}

fn is_link_like(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT: junction, symlink or cloud placeholder.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn identity_from_meta(meta: &Metadata) -> TargetIdentity {
    let (dev, ino) = file_identity(meta);
    TargetIdentity {
        existed: true,
        len: Some(meta.len()),
        mtime_ms: mtime_ms(meta),
        dev,
        ino,
    }
}

/// Validate a user-selected save path and resolve it to a canonical parent
/// directory. Relative paths, parent traversal, symlinked targets and
/// non-regular targets are rejected; a symlinked parent is resolved once and
/// the resolved directory identity is recorded.
pub(crate) fn resolve_target(raw: &str) -> Result<ResolvedTarget, BrowserError> {
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(invalid("target-invalid"));
    }
    if raw.chars().count() > MAX_TARGET_CHARS {
        return Err(invalid("target-invalid"));
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(invalid("target-relative"));
    }
    let mut saw_parent_dir = false;
    for component in path.components() {
        match component {
            Component::ParentDir => return Err(invalid("target-traversal")),
            Component::CurDir => return Err(invalid("target-invalid")),
            Component::RootDir | Component::Prefix(_) => {}
            Component::Normal(_) => {
                if saw_parent_dir {
                    // unreachable: ParentDir already rejected
                }
            }
        }
        let _ = &mut saw_parent_dir;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| invalid("target-invalid"))?
        .to_owned();
    if file_name.is_empty()
        || file_name == "."
        || file_name == ".."
        || file_name.len() > MAX_FILE_NAME_BYTES
        || file_name.chars().any(char::is_control)
    {
        return Err(invalid("target-invalid"));
    }
    let raw_parent = path.parent().ok_or_else(|| invalid("target-invalid"))?;
    let parent_meta = std::fs::metadata(raw_parent).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            storage("target-parent-missing")
        } else {
            storage("target-parent-inaccessible")
        }
    })?;
    if !parent_meta.is_dir() {
        return Err(storage("target-parent-not-directory"));
    }
    let canonical_parent =
        std::fs::canonicalize(raw_parent).map_err(|_| storage("target-parent-inaccessible"))?;
    let canonical_meta =
        std::fs::metadata(&canonical_parent).map_err(|_| storage("target-parent-inaccessible"))?;
    if !canonical_meta.is_dir() {
        return Err(storage("target-parent-not-directory"));
    }
    let (dev, ino) = file_identity(&canonical_meta);
    let dir_identity = DirIdentity {
        canonical: canonical_parent.to_string_lossy().into_owned(),
        dev,
        ino,
    };
    let target = canonical_parent.join(&file_name);
    let target_identity = match std::fs::symlink_metadata(&target) {
        Ok(meta) => {
            if is_link_like(&meta) {
                return Err(invalid("target-symlink"));
            }
            if !meta.is_file() {
                return Err(invalid("target-invalid"));
            }
            identity_from_meta(&meta)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => TargetIdentity::default(),
        Err(_) => return Err(storage("target-inspect")),
    };
    Ok(ResolvedTarget {
        canonical_parent,
        file_name,
        target,
        dir_identity,
        target_identity,
    })
}

/// Re-check that the recorded target directory is still the same directory.
pub(crate) fn verify_dir_identity(identity: &DirIdentity) -> Result<PathBuf, BrowserError> {
    let recorded = PathBuf::from(&identity.canonical);
    let canonical = std::fs::canonicalize(&recorded).map_err(|_| storage("target-dir-changed"))?;
    let meta = std::fs::metadata(&canonical).map_err(|_| storage("target-dir-changed"))?;
    if !meta.is_dir() {
        return Err(storage("target-dir-changed"));
    }
    let (dev, ino) = file_identity(&meta);
    if identity.dev.is_some()
        && identity.ino.is_some()
        && (identity.dev != dev || identity.ino != ino)
    {
        return Err(storage("target-dir-changed"));
    }
    Ok(canonical)
}

pub(crate) fn partial_path_for(parent: &Path, task_id: &str) -> PathBuf {
    parent.join(format!(".taomni-{task_id}.part"))
}

pub(crate) fn expected_partial_path(target: &Path, task_id: &str) -> Result<PathBuf, BrowserError> {
    let parent = target.parent().ok_or_else(|| invalid("target-invalid"))?;
    Ok(partial_path_for(parent, task_id))
}

/// Inspect the task's partial without following links. A missing partial is
/// reported as `exists = false`; a link/directory at the partial path is an
/// error because cleanup or resumption would otherwise touch another file.
pub(crate) fn inspect_partial(
    partial: &Path,
    expected_parent: &Path,
    task_id: &str,
) -> Result<PartialInspection, BrowserError> {
    if partial != partial_path_for(expected_parent, task_id) {
        return Err(storage("partial-identity"));
    }
    match std::fs::symlink_metadata(partial) {
        Ok(meta) => {
            if is_link_like(&meta) || !meta.is_file() {
                return Err(storage("partial-invalid"));
            }
            Ok(PartialInspection {
                exists: true,
                len: meta.len(),
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(PartialInspection {
            exists: false,
            len: 0,
        }),
        Err(_) => Err(storage("partial-inspect")),
    }
}

fn open_no_follow(path: &Path, options: &mut OpenOptions) -> std::io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
        options.mode(0o600);
    }
    options.open(path)
}

/// Create or truncate the partial for a fresh write. Returns a Tokio file.
pub(crate) fn open_partial_fresh(
    partial: &Path,
    expected_parent: &Path,
    task_id: &str,
) -> Result<tokio::fs::File, BrowserError> {
    inspect_partial(partial, expected_parent, task_id)?;
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    let file = open_no_follow(partial, &mut options).map_err(|_| storage("partial-create"))?;
    Ok(tokio::fs::File::from_std(file))
}

/// Open the existing partial for append at `offset`, verifying its identity and
/// length first.
pub(crate) fn open_partial_append(
    partial: &Path,
    expected_parent: &Path,
    task_id: &str,
    offset: u64,
) -> Result<tokio::fs::File, BrowserError> {
    let inspection = inspect_partial(partial, expected_parent, task_id)?;
    if !inspection.exists {
        return Err(storage("partial-missing"));
    }
    if inspection.len != offset {
        return Err(storage("partial-changed"));
    }
    let mut options = OpenOptions::new();
    options.write(true);
    let mut file = open_no_follow(partial, &mut options).map_err(|_| storage("partial-open"))?;
    let len = file
        .metadata()
        .map_err(|_| storage("partial-inspect"))?
        .len();
    if len != offset {
        return Err(storage("partial-changed"));
    }
    file.seek(SeekFrom::End(0))
        .map_err(|_| storage("partial-open"))?;
    Ok(tokio::fs::File::from_std(file))
}

/// Remove a partial after validating that the path still names this task's
/// regular file. Returns whether a file was removed.
pub(crate) fn remove_partial(
    partial: &Path,
    expected_parent: &Path,
    task_id: &str,
) -> Result<bool, BrowserError> {
    let inspection = inspect_partial(partial, expected_parent, task_id)?;
    if !inspection.exists {
        return Ok(false);
    }
    match std::fs::remove_file(partial) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(storage("partial-remove")),
    }
}

/// Truncate an existing partial to zero without deleting it (used before an
/// explicit restart/retry so an existing regular file is reset in place).
pub(crate) fn reset_partial(
    partial: &Path,
    expected_parent: &Path,
    task_id: &str,
) -> Result<(), BrowserError> {
    let inspection = inspect_partial(partial, expected_parent, task_id)?;
    if !inspection.exists {
        return Ok(());
    }
    let mut options = OpenOptions::new();
    options.write(true);
    let file = open_no_follow(partial, &mut options).map_err(|_| storage("partial-open"))?;
    file.set_len(0).map_err(|_| storage("partial-reset"))?;
    file.sync_all().map_err(|_| storage("partial-reset"))?;
    Ok(())
}

/// Hash a file synchronously (restore/recovery paths).
pub(crate) fn hash_file_sync(path: &Path) -> Result<String, BrowserError> {
    let mut file = File::open(path).map_err(|_| storage("hash-open"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|_| storage("hash-read"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Hash a file asynchronously (worker verification paths).
pub(crate) async fn hash_file_async(path: &Path) -> Result<String, BrowserError> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| storage("hash-open"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|_| storage("hash-read"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Whether the target file currently hashes to `expected` (missing target is
/// `Ok(false)`). Used to distinguish "already published before a crash".
pub(crate) fn target_matches_digest(target: &Path, expected: &str) -> bool {
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.is_file() && !is_link_like(&meta) => hash_file_sync(target)
            .map(|digest| digest == expected)
            .unwrap_or(false),
        _ => false,
    }
}

/// Stable dedupe key over the normalized request URL and the canonical target
/// path (case-folded on case-insensitive platforms). The URL itself is not
/// recoverable from this key.
pub(crate) fn dedupe_key_for(url: &str, canonical_target: &Path) -> String {
    #[cfg(any(windows, target_os = "macos"))]
    let path_key = canonical_target.to_string_lossy().to_lowercase();
    #[cfg(not(any(windows, target_os = "macos")))]
    let path_key = canonical_target.to_string_lossy().into_owned();
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    hasher.update(b"\n");
    hasher.update(path_key.as_bytes());
    hex::encode(hasher.finalize())
}

pub(crate) struct PublishRequest<'a> {
    pub partial: &'a Path,
    pub target: &'a Path,
    pub file_name: &'a str,
    pub task_id: &'a str,
    pub overwrite: bool,
    pub dir_identity: &'a DirIdentity,
    pub recorded_target: &'a TargetIdentity,
}

/// Atomically move the verified partial onto the target. The old target stays
/// untouched until the final rename; failures never remove or truncate it.
pub(crate) fn publish_partial(request: &PublishRequest<'_>) -> Result<(), BrowserError> {
    let canonical_parent = verify_dir_identity(request.dir_identity)?;
    let target = canonical_parent.join(request.file_name);
    if target != request.target {
        return Err(storage("target-dir-changed"));
    }
    let partial = request.partial;
    let inspection = inspect_partial(partial, canonical_parent.as_path(), request.task_id)?;
    if !inspection.exists {
        return Err(storage("partial-missing"));
    }
    let current_target = match std::fs::symlink_metadata(&target) {
        Ok(meta) => {
            if is_link_like(&meta) {
                return Err(overwrite_required("target-invalid"));
            }
            if !meta.is_file() {
                return Err(overwrite_required("target-invalid"));
            }
            Some(identity_from_meta(&meta))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(storage("target-inspect")),
    };
    match &current_target {
        None => {
            if request.overwrite && request.recorded_target.existed {
                // The user confirmed replacing the old file and it vanished;
                // publishing a new file is consistent with that intent.
            } else if !request.overwrite && request.recorded_target.existed {
                return Err(overwrite_required("target-changed"));
            }
        }
        Some(current) => {
            if !request.overwrite {
                return Err(overwrite_required("overwrite-required"));
            }
            if request.recorded_target.existed {
                // The same file must still be at the path: same inode (where
                // available) and unchanged length/mtime since the user
                // confirmed the replacement. In-place edits count as changed.
                let same_inode = match (
                    request.recorded_target.dev,
                    request.recorded_target.ino,
                    current.dev,
                    current.ino,
                ) {
                    (Some(a), Some(b), Some(c), Some(d)) => a == c && b == d,
                    _ => true,
                };
                let same_meta = request.recorded_target.len == current.len
                    && request.recorded_target.mtime_ms == current.mtime_ms;
                if !(same_inode && same_meta) {
                    return Err(overwrite_required("target-changed"));
                }
            } else {
                // A file appeared where none existed when the user chose the
                // path; require a fresh confirmation rather than clobbering it.
                return Err(overwrite_required("target-changed"));
            }
        }
    }
    if request.overwrite {
        crate::atomic_replace::retry(|| std::fs::rename(partial, &target))
            .map_err(|_| storage("publish"))?;
    } else {
        match rename_noreplace(partial, &target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(overwrite_required("overwrite-required"));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(storage("partial-missing"));
            }
            Err(_) => return Err(storage("publish")),
        }
    }
    sync_dir(&canonical_parent);
    Ok(())
}

/// Best-effort provenance markers without any URL/query text. The encrypted
/// task journal remains the authoritative source record; Linux gets xattrs,
/// other platforms keep the journal record only.
pub(crate) fn write_provenance(
    target: &Path,
    host: Option<&str>,
    sha256: &str,
    downloaded_at: u64,
) {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = CString::new(target.as_os_str().as_bytes()) else {
            return;
        };
        let set = |name: &str, value: &str| {
            let Ok(cname) = CString::new(name) else {
                return;
            };
            let bytes = value.as_bytes();
            // SAFETY: all pointers are valid for the duration of the call.
            unsafe {
                libc::setxattr(
                    path.as_ptr(),
                    cname.as_ptr(),
                    bytes.as_ptr().cast(),
                    bytes.len(),
                    0,
                );
            }
        };
        set("user.taomni.sha256", sha256);
        set("user.taomni.downloaded_at", &downloaded_at.to_string());
        if let Some(host) = host {
            let safe: String = host
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
                .take(255)
                .collect();
            if !safe.is_empty() {
                set("user.taomni.origin.host", &safe);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (target, host, sha256, downloaded_at);
    }
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(handle) = File::open(dir) {
            let _ = handle.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

/// Rename without replacing an existing destination. Linux uses
/// `renameat2(RENAME_NOREPLACE)`; other Unix/Windows fall back to a hard link
/// (same directory, hence same filesystem) and finally a checked rename.
fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        if let (Ok(c_from), Ok(c_to)) = (
            CString::new(from.as_os_str().as_bytes()),
            CString::new(to.as_os_str().as_bytes()),
        ) {
            // SAFETY: valid NUL-terminated paths for the duration of the call.
            let result = unsafe {
                libc::renameat2(
                    libc::AT_FDCWD,
                    c_from.as_ptr(),
                    libc::AT_FDCWD,
                    c_to.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            if result == 0 {
                return Ok(());
            }
            let error = std::io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EEXIST) => return Err(std::io::ErrorKind::AlreadyExists.into()),
                Some(libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP) => {
                    return rename_noreplace_fallback(from, to);
                }
                _ => return Err(error),
            }
        }
    }
    rename_noreplace_fallback(from, to)
}

fn rename_noreplace_fallback(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Ok(()) => {
            // The verified inode is now visible at the target; the extra name
            // is cleanup. A failure here must not turn a published file into
            // a failure, so only try to remove it.
            let _ = std::fs::remove_file(from);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(std::io::ErrorKind::AlreadyExists.into())
        }
        Err(_) => {
            if std::fs::symlink_metadata(to).is_ok() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::rename(from, to)
        }
    }
}

/// Ensure a directory with owner-only permissions. Used for private journal
/// directories; existing directories are left as-is.
pub(crate) fn ensure_private_dir(dir: &Path) -> Result<(), BrowserError> {
    if std::fs::symlink_metadata(dir).is_ok() {
        let meta = std::fs::symlink_metadata(dir).map_err(|_| storage("journal-dir"))?;
        if is_link_like(&meta) || !meta.is_dir() {
            return Err(storage("journal-dir"));
        }
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir).map_err(|_| storage("journal-dir"))
}

/// Write a private regular file via temp + fsync + rename, mode 0600.
pub(crate) fn write_private_atomic(
    dir: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<(), BrowserError> {
    ensure_private_dir(dir)?;
    let final_path = dir.join(file_name);
    if let Ok(meta) = std::fs::symlink_metadata(&final_path) {
        if is_link_like(&meta) || !meta.is_file() {
            return Err(storage("journal-invalid"));
        }
    }
    let temp_path = dir.join(format!("{file_name}.tmp"));
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    let mut file =
        open_no_follow(&temp_path, &mut options).map_err(|_| storage("journal-write"))?;
    file.write_all(bytes)
        .map_err(|_| storage("journal-write"))?;
    file.sync_all().map_err(|_| storage("journal-write"))?;
    drop(file);
    std::fs::rename(&temp_path, &final_path).map_err(|_| storage("journal-write"))?;
    sync_dir(dir);
    Ok(())
}

#[cfg(test)]
#[path = "tests/publish.rs"]
mod tests;
