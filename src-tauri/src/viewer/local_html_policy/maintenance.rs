//! First migration runs outside the shared desktop runtime. The trusted
//! coordinator supplies scalar renderer evidence, never a database name or
//! arbitrary identity path. Normal startup binds existing rows separately.
#[cfg(test)]
use super::{Evidence, Marker, Policy, legacy_source};
use super::{InitializeError, init_schema};
use crate::{
    backup::restore::{JOURNAL_FILE, RESTORE_INTENT_FILE},
    runtime::paths::ProfilePaths,
    viewer::{document_target::check_link_count, local_html::is_link_like},
};
use rusqlite::{Connection, OpenFlags};
use std::{fs, path::Path};
use taomni_profile_locks::{LegacyUpgradeLease, ProfileRestoreLease, ProfileRoot};

#[derive(Debug, thiserror::Error)]
pub(crate) enum MaintenanceError {
    #[error("document-policy-profile-busy")]
    Busy,
    #[error("document-policy-recovery-pending")]
    RecoveryPending,
    #[error("document-policy-profile-unavailable")]
    Unavailable,
    #[error(transparent)]
    Initialize(#[from] InitializeError),
}

impl From<rusqlite::Error> for MaintenanceError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Initialize(InitializeError::Database(error))
    }
}

fn pending(data: &Path) -> Result<bool, MaintenanceError> {
    // An unreadable or dangling marker is never equivalent to absence.
    for name in [RESTORE_INTENT_FILE, JOURNAL_FILE] {
        match fs::symlink_metadata(data.join(name)) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(MaintenanceError::Unavailable),
            Ok(_) => return Ok(true),
        }
    }
    Ok(crate::plugin::migration_commit::recovery_pending(data)
        .map_err(|_| MaintenanceError::Unavailable)?
        || crate::plugin::migration_mail_provision::queued_pending(data)
            .map_err(|_| MaintenanceError::Unavailable)?)
}

/// Call only from an offline transition after the old writer is retired.
/// Acquiring both locks is required even for a single-process caller. Old
/// binaries know only the mode lock. The shared runtime must never drop its
/// own leases to force this operation through.
#[cfg(test)]
pub(crate) fn initialize_quiescent_profile(
    paths: &ProfilePaths,
    frontend: impl FnOnce() -> (Evidence<Marker>, Evidence<bool>),
) -> Result<Policy, MaintenanceError> {
    quiescent(paths, |db, locked| {
        Ok(legacy_source::initialize_from_profile(
            db, locked, frontend,
        )?)
    })
}

pub(super) fn quiescent<T>(
    paths: &ProfilePaths,
    under_locks: impl FnOnce(&mut Connection, &ProfilePaths) -> Result<T, MaintenanceError>,
) -> Result<T, MaintenanceError> {
    let unavailable = |_| MaintenanceError::Unavailable;
    if paths.browser_partition.is_some() {
        return Err(MaintenanceError::Unavailable);
    }
    let root_metadata = fs::symlink_metadata(&paths.data).map_err(unavailable)?;
    if !root_metadata.is_dir() || is_link_like(&root_metadata) {
        return Err(MaintenanceError::Unavailable);
    }
    let root = ProfileRoot::prepare(&paths.data).map_err(|_| MaintenanceError::Unavailable)?;
    let _mode = LegacyUpgradeLease::try_acquire(&root).map_err(lease_error)?;
    let _profile = ProfileRestoreLease::try_acquire(&root).map_err(lease_error)?;
    let data = root.path();
    if pending(data)? {
        return Err(MaintenanceError::RecoveryPending);
    }

    // Never create an empty app database ahead of the legacy database rename.
    // All reads and writes use the fixed main database of this locked profile.
    let path = data.join("taomni.db");
    let file = crate::plugin::data_contract::open_regular(&path)
        .map_err(|_| MaintenanceError::Unavailable)?;
    check_link_count(&file).map_err(|_| MaintenanceError::Unavailable)?;
    let mut db = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| MaintenanceError::Unavailable)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")
        .map_err(|_| MaintenanceError::Unavailable)?;
    init_schema(&db).map_err(InitializeError::from)?;
    let locked_paths = ProfilePaths::isolated(data);
    under_locks(&mut db, &locked_paths)
}

fn lease_error(error: taomni_profile_locks::LeaseError) -> MaintenanceError {
    match error {
        taomni_profile_locks::LeaseError::Busy(_) => MaintenanceError::Busy,
        _ => MaintenanceError::Unavailable,
    }
}

#[cfg(test)]
mod tests;
