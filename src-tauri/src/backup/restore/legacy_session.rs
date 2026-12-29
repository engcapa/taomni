//! Exclude redundant Browser rows in a mixed archive's session database.
//! The public manifest remains the original inventory. Only the restart
//! intent uses the digest of the newly sanitized, disposable staging copy.
use super::super::{
    legacy_browser,
    manifest::{BackupFileEntry, file_sha256},
};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub(super) const MEMBER: &str = "databases/taomni.db";

/// Caller owns this disposable copy. Verify it independently before changing
/// it, otherwise a changed input could acquire a freshly trusted digest.
pub(super) fn sanitize_private_copy(
    copy: &Path,
    original: &BackupFileEntry,
) -> Result<BackupFileEntry, String> {
    if original.path != MEMBER
        || std::fs::metadata(copy).map_err(|e| e.to_string())?.len() != original.size_bytes
        || file_sha256(copy).map_err(|e| e.to_string())? != original.sha256
    {
        return Err("Staged restore data changed".into());
    }
    let db = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|_| "Invalid SQLite backup")?;
    // Use a single file so the derived digest and later replacement include
    // every committed change, even when the source was backed up in WAL mode.
    let mode: String = db
        .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
        .map_err(|_| "browser-backup-snapshot")?;
    if mode != "delete" {
        return Err("browser-backup-snapshot".into());
    }
    legacy_browser::omit_legacy_snapshot_rows(&db)?;
    let check: String = db
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|_| "Invalid SQLite backup")?;
    if check != "ok" {
        return Err("SQLite backup check failed".into());
    }
    db.close().map_err(|_| "browser-backup-snapshot")?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(copy)
        .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(BackupFileEntry {
        path: original.path.clone(),
        size_bytes: file.metadata().map_err(|e| e.to_string())?.len(),
        sha256: file_sha256(copy).map_err(|e| e.to_string())?,
    })
}

pub(super) struct SessionCopy {
    pub(super) database: PathBuf,
    _directory: tempfile::TempDir,
}

/// Earlier builds left the original session bytes in the pending directory.
/// Preserve that input and its digest in case a later step fails and retries.
pub(super) fn copy_old_staging(
    app_data: &Path,
    source: &Path,
    entry: &BackupFileEntry,
) -> Result<SessionCopy, String> {
    use std::io::Read;
    let source = crate::plugin::data_contract::open_regular(source)
        .map_err(|_| "Staged restore data changed")?;
    let directory = tempfile::Builder::new()
        .prefix(".restore-core-session-")
        .tempdir_in(app_data)
        .map_err(|e| e.to_string())?;
    let database = directory.path().join("taomni.db");
    let mut file = std::fs::File::create_new(&database).map_err(|e| e.to_string())?;
    std::io::copy(
        &mut source.take(entry.size_bytes.saturating_add(1)),
        &mut file,
    )
    .map_err(|e| e.to_string())?;
    drop(file);
    sanitize_private_copy(&database, entry)?;
    Ok(SessionCopy {
        database,
        _directory: directory,
    })
}
