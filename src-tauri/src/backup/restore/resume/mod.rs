//! Resume publication of an already complete staging tree. No archive
//! member is written, removed, moved or opened for writing on this path.
use super::{
    BackupManifest, JOURNAL_FILE, PENDING_RESTORE_DIR, RESTORE_INTENT_FILE, RestoreIntent,
    StageRestoreResult, agent,
};
use crate::orchestration::store::snapshot::Directory;
use std::path::Path;

mod inventory;
pub(super) use inventory::{cleanup_directory, cleanup_file};
#[cfg(test)]
mod tests;

const FAILED: &str = "AGENT_STAGING_UNVERIFIED";
const EXPIRED: &str = "AGENT_RESTORE_REVIEW_CHANGED";
const PENDING: &str = "AGENT_RESTORE_ALREADY_PENDING";
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Offer {
    pub(super) id: String,
    pub(super) files: usize,
    pub(super) bytes: String,
}

pub(super) struct Recovery {
    pub(super) offer: Offer,
    identity: String,
}

pub(super) fn create_private(base: &Path, path: &Path) -> Result<std::fs::File> {
    let mut parent = base.to_owned();
    let mut pin = Directory::open(base)?;
    let relative = path
        .parent()
        .and_then(|p| p.strip_prefix(base).ok())
        .ok_or(FAILED)?;
    for part in relative.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(FAILED.into());
        };
        parent.push(name);
        let child = agent::private_child(&parent)?;
        pin.verify()?;
        pin = child;
    }
    pin.create_file(path)
}

fn absent(path: &Path) -> bool {
    matches!(path.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
}

fn unpaired(root: &Path) -> Result<()> {
    if !absent(&root.join(RESTORE_INTENT_FILE)) || !absent(&root.join(JOURNAL_FILE)) {
        return Err(PENDING.into());
    }
    Ok(())
}

// The normal, restarted and resumed paths check the same original
// archive target. Never change a descriptor from a running desktop.
// A precise read-sharing diagnostic is still not a restore permission.
#[cfg(windows)]
pub(super) fn check_staging_permissions(
    profile: &Path,
    manifest: &BackupManifest,
    staged_intent: bool,
) -> Result<()> {
    use taomni_profile_locks::windows_private_files::staged_archive_needs_review;
    let pending = profile.join(PENDING_RESTORE_DIR);
    let owner = Directory::open(profile).map_err(|_| FAILED)?;
    if !absent(&profile.join(JOURNAL_FILE))
        || owner
            .member(&profile.join(RESTORE_INTENT_FILE))
            .map_err(|_| FAILED)?
            != staged_intent
    {
        return Err(FAILED.into());
    }
    let member = manifest
        .files
        .iter()
        .find(|entry| entry.path == agent::ARCHIVE)
        .ok_or(FAILED)?;
    // Recheck the chain up to the volume root even for an already
    // private target. A parent can become replaceable after maintenance.
    let shared = staged_archive_needs_review(profile, member.size_bytes, staged_intent)
        .map_err(|_| FAILED)?;
    if shared {
        return Err(inventory::denial(manifest, |bytes| bytes == member.size_bytes).into());
    }
    let root = Directory::open(&pending).map_err(|_| FAILED)?;
    let db = agent::inspect_archive_file(&pending.join(agent::ARCHIVE)).map_err(|_| FAILED)?;
    db.verify().map_err(|_| FAILED)?;
    root.verify().map_err(|_| FAILED)?;
    owner.verify().map_err(|_| FAILED.into())
}

pub(super) fn discover(profile: &Path, manifest: &BackupManifest) -> Result<Option<Recovery>> {
    unpaired(profile)?;
    if absent(&profile.join(PENDING_RESTORE_DIR)) {
        return Ok(None);
    }
    #[cfg(windows)]
    check_staging_permissions(profile, manifest, false)?;
    let (identity, bytes) = inventory::inspect(profile, manifest)?;
    unpaired(profile)?;
    Ok(Some(Recovery {
        identity,
        offer: Offer {
            id: uuid::Uuid::new_v4().simple().to_string(),
            files: manifest.files.len(),
            bytes: bytes.to_string(),
        },
    }))
}

// A read-only SQLite connection can create sidecars in some journal
// modes. These files were compared against the verified archive and have
// no sidecars. Never let SQLite change them during interrupted recovery.
fn verify_databases(profile: &Path, manifest: &BackupManifest) -> Result<()> {
    let plugins = super::super::plugins::contracts::validate_manifest(manifest)?;
    for entry in &manifest.files {
        if entry.path != agent::ARCHIVE
            && !super::super::plugins::contracts::is_sqlite(&plugins, &entry.path)
        {
            continue;
        }
        let path = profile.join(PENDING_RESTORE_DIR).join(&entry.path);
        let pin = (entry.path == agent::ARCHIVE)
            .then(|| agent::inspect_archive_file(&path))
            .transpose()
            .map_err(|_| FAILED)?;
        let mut uri = url::Url::from_file_path(&path).map_err(|_| FAILED)?;
        uri.set_query(Some("immutable=1"));
        let db = rusqlite::Connection::open_with_flags(
            uri.as_str(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )
        .map_err(|_| FAILED)?;
        let state: String = db
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(|_| FAILED)?;
        if state != "ok" {
            return Err(FAILED.into());
        }
        if pin.is_some() {
            crate::orchestration::store::schema::verify_read_only_schema(&db)
                .map_err(|_| FAILED)?;
        }
        db.close().map_err(|_| FAILED)?;
        if let Some(pin) = pin {
            pin.verify().map_err(|_| FAILED)?;
        }
    }
    Ok(())
}

pub(super) fn verify_on_restart(profile: &Path, intent: &RestoreIntent) -> Result<()> {
    if intent.resumed_staging.is_some() && !absent(&profile.join(JOURNAL_FILE)) {
        return Err(FAILED.into());
    }
    verify_staging_identity(profile, intent)
}

// A committed restart may still have the instruction. Recheck the original
// resumed tree without authorizing a second application of that instruction.
pub(super) fn verify_staging_identity(profile: &Path, intent: &RestoreIntent) -> Result<()> {
    let Some(expected) = &intent.resumed_staging else {
        return Ok(());
    };
    if !agent::included(&intent.manifest)
        || inventory::inspect(profile, &intent.manifest)?.0 != *expected
    {
        return Err(FAILED.into());
    }
    Ok(())
}

impl Recovery {
    pub(super) fn publish<G>(
        &self,
        profile: &Path,
        manifest: BackupManifest,
        consent: &str,
        guard: impl Fn() -> Result<G>,
    ) -> Result<StageRestoreResult> {
        if consent != self.offer.id
            || self.offer.files != manifest.files.len()
            || !agent::included(&manifest)
        {
            return Err(EXPIRED.into());
        }
        drop(guard()?);
        unpaired(profile)?;
        #[cfg(windows)]
        check_staging_permissions(profile, &manifest, false)?;
        let original = Directory::open(profile).map_err(|_| FAILED)?;
        let staging = Directory::open(&profile.join(PENDING_RESTORE_DIR)).map_err(|_| FAILED)?;
        super::super::plugins::check_restore_dependencies(profile, &manifest)?;
        agent::check_safety_copy(profile)?;
        if inventory::inspect(profile, &manifest)?.0 != self.identity {
            return Err(FAILED.into());
        }
        verify_databases(profile, &manifest)?;
        let mut prepared = tempfile::NamedTempFile::new_in(profile).map_err(|_| FAILED)?;
        let intent = RestoreIntent {
            staged_at: super::super::model::now_ms(),
            manifest: manifest.clone(),
            resumed_staging: Some(self.identity.clone()),
        };
        serde_json::to_writer_pretty(&mut prepared, &intent).map_err(|_| FAILED)?;
        prepared.as_file().sync_all().map_err(|_| FAILED)?;
        // No expensive hashing, archive or database checks under the Vault
        // gate. The restart path checks all identities and bytes once more.
        if inventory::inspect(profile, &manifest)?.0 != self.identity {
            return Err(FAILED.into());
        }
        agent::check_safety_copy(profile)?;
        #[cfg(windows)]
        check_staging_permissions(profile, &manifest, false)?;
        let _permit = guard()?;
        original.verify().map_err(|_| FAILED)?;
        staging.verify().map_err(|_| FAILED)?;
        unpaired(profile)?;
        let file = prepared
            .persist_noclobber(profile.join(RESTORE_INTENT_FILE))
            .map_err(|_| PENDING)?;
        drop(file);
        drop(_permit);
        #[cfg(unix)]
        if let Ok(folder) = std::fs::File::open(profile) {
            let _ = folder.sync_all();
        }
        Ok(StageRestoreResult {
            manifest,
            restart_required: true,
            message: "Interrupted backup verified and ready for restart.".into(),
        })
    }
}
