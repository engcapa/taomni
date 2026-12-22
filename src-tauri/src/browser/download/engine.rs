//! Engine-managed download capture helpers shared by the native driver and
//! the download service (R08).
//!
//! Engine-owned responses (site cookies/auth, redirects, one-time URLs, HTML
//! login pages, unknown or non-`GET` methods) must never be re-issued by the
//! independent managed client. Instead the native engine keeps its own request
//! and writes the body into an app-private temp file:
//!
//! `<data>/browser/private/downloads/engine/<transfer-id>.part`
//!
//! The directory is owner-only (`0700`), the name is an opaque transfer id
//! (UUID-like, never a URL, host, filename or credential), and the file is
//! never the user's final target. Core imports it into the per-task partial
//! next to the chosen target only after the user picks a path, verifies it and
//! then publishes atomically.
//!
//! `DownloadManager` receives the native engine operations as closures
//! (`EngineHooks`) attached from the service layer, so this module never
//! depends on the driver implementation and unit tests can supply a fake
//! engine.

use super::publish;
use crate::browser::model::{BrowserError, EngineDownloadStatus, ErrorCode};
use crate::runtime::paths::ProfilePaths;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Query one engine-managed transfer by opaque id. Never performs network I/O.
pub type EngineStatusFn =
    Arc<dyn Fn(&str) -> Result<EngineDownloadStatus, BrowserError> + Send + Sync>;
/// Abort an engine-managed transfer and remove its private temp file.
pub type EngineCancelFn = Arc<dyn Fn(&str) -> Result<(), BrowserError> + Send + Sync>;

/// Native engine capabilities installed on a [`super::DownloadManager`].
#[derive(Clone)]
pub struct EngineHooks {
    /// Release exactly the already admitted native response; never issue a GET.
    pub accept: Arc<dyn Fn(&str) -> Result<(), BrowserError> + Send + Sync>,
    pub status: EngineStatusFn,
    pub cancel: EngineCancelFn,
}

const ENGINE_DIR: &str = "engine";
const MAX_TRANSFER_ID: usize = 64;

/// Opaque transfer ids are UUID-like: ASCII alphanumeric, `-` or `_`.
pub fn valid_transfer_id(id: &str) -> bool {
    (8..=MAX_TRANSFER_ID).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Directory that holds only engine-capture temp files for this profile.
pub(crate) fn engine_dir(paths: &ProfilePaths) -> PathBuf {
    crate::browser::paths::downloads_dir(paths).join(ENGINE_DIR)
}

/// Deterministic private temp path for a transfer id. `None` when the id is
/// not opaque/safe: user or URL text is never joined into a path.
pub fn engine_temp_file(paths: &ProfilePaths, transfer_id: &str) -> Option<PathBuf> {
    valid_transfer_id(transfer_id).then(|| engine_dir(paths).join(format!("{transfer_id}.part")))
}

/// Create the owner-only engine directory and return the destination path for
/// a new transfer. Called by the native driver before the engine starts.
pub fn prepare_engine_temp(
    paths: &ProfilePaths,
    transfer_id: &str,
) -> Result<PathBuf, BrowserError> {
    let path = engine_temp_file(paths, transfer_id).ok_or_else(|| {
        BrowserError::new(ErrorCode::StorageFailed, false).detail("engine-transfer-id")
    })?;
    crate::browser::paths::ensure_private_dir(paths, Some("downloads"))?;
    publish::ensure_private_dir(&engine_dir(paths))?;
    Ok(path)
}

fn discard_path(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.is_file() => {
            std::fs::remove_file(path).is_ok()
        }
        _ => false,
    }
}

/// Remove one engine temp file (best effort). Returns whether it was removed.
pub(crate) fn discard_engine_temp(paths: &ProfilePaths, transfer_id: &str) -> bool {
    let Some(path) = engine_temp_file(paths, transfer_id) else {
        return false;
    };
    discard_path(&path)
}

/// Remove every engine temp file that no kept task references (restore
/// reconciliation and shutdown cleanup). Returns the number of files removed.
pub(crate) fn prune_engine_temps(paths: &ProfilePaths, keep: &HashSet<String>) -> usize {
    let dir = engine_dir(paths);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(id) = name.strip_suffix(".part") else {
            continue;
        };
        if keep.contains(id) {
            continue;
        }
        if discard_path(&entry.path()) {
            removed += 1;
        }
    }
    removed
}

/// Total length of an engine temp file, if it is a regular non-link file.
pub(crate) fn engine_temp_len(paths: &ProfilePaths, transfer_id: &str) -> Option<u64> {
    let path = engine_temp_file(paths, transfer_id)?;
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    Some(meta.len())
}
