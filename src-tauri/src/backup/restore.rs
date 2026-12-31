//! Restore staging; verification, paths and restart transaction have separate owners.
mod agent;
mod archive;
mod journal;
mod paths;
mod rdp_pins;
mod resume;
pub(in crate::backup) mod review;

use super::manifest::BackupManifest;
use archive::{verified_archive, verified_archive_with_context};
pub(crate) use journal::JOURNAL_FILE;
pub use journal::apply_pending_restore;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::Path;
use tauri::AppHandle;

pub const RESTORE_INTENT_FILE: &str = "restore_intent.json";
pub const PENDING_RESTORE_DIR: &str = ".pending_restore";

// A failed metadata lookup or a dangling link is evidence of a possible
// pending restore. The exclusive owner must resolve it before normal use.
pub(super) fn has_pending_control(root: &Path) -> bool {
    [JOURNAL_FILE, RESTORE_INTENT_FILE].into_iter().any(|name| {
        let result = root.join(name).symlink_metadata();
        !matches!(result, Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageRestoreResult {
    pub manifest: BackupManifest,
    pub restart_required: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RestoreIntent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resumed_staging: Option<String>,
    staged_at: i64,
    manifest: BackupManifest,
}

pub(crate) fn inspect_archive_with_context(
    path: &Path,
    password: Option<&str>,
    context: &super::snapshot_context::SnapshotContext,
) -> Result<BackupManifest, String> {
    context.begin("verifying", None)?;
    verified_archive_with_context(path, password, context).map(|(manifest, _)| manifest)
}

pub fn inspect_archive(path: &Path, password: Option<&str>) -> Result<BackupManifest, String> {
    verified_archive(path, password).map(|(m, _)| m)
}
pub fn stage_restore(
    app: &AppHandle,
    path: &Path,
    password: Option<&str>,
) -> Result<StageRestoreResult, String> {
    stage_restore_to_dir(&crate::resolved_app_data_dir(app)?, path, password)
}

pub fn stage_restore_to_dir(
    app_data: &Path,
    path: &Path,
    password: Option<&str>,
) -> Result<StageRestoreResult, String> {
    let (manifest, archive) = verified_archive(path, password)?;
    stage_verified(app_data, manifest, archive, || Ok(()))
}

fn stage_verified<G>(
    app_data: &Path,
    manifest: BackupManifest,
    mut archive: zip::ZipArchive<File>,
    check_owner: impl Fn() -> Result<G, String>,
) -> Result<StageRestoreResult, String> {
    if agent::included(&manifest) {
        drop(check_owner()?);
    }
    super::plugins::check_restore_dependencies(app_data, &manifest)?;
    let plugin_entries = super::plugins::contracts::validate_manifest(&manifest)?;
    if has_pending_control(app_data) {
        if agent::included(&manifest) {
            return Err("AGENT_RESTORE_ALREADY_PENDING".into());
        }
        return Err("A restore is already staged; restart before preparing another restore".into());
    }
    if agent::included(&manifest) {
        agent::prepare_profile(app_data)?;
        agent::check_safety_copy(app_data)?;
    } else {
        std::fs::create_dir_all(app_data).map_err(|e| e.to_string())?;
    }
    let temp = crate::orchestration::store::snapshot::temporary(app_data, ".restore-verify-")?;
    let agent_stage = agent::prepare_staging(app_data, temp.path(), &manifest)?;
    for entry in &manifest.files {
        let output = temp.path().join(&entry.path);
        let mut out = if let Some(agent_folder) = agent_stage.as_ref() {
            if entry.path == agent::ARCHIVE {
                agent_folder.create_file(&output)?
            } else {
                // Keep every member private so the recovered tree can
                // be verified without depending on the process umask.
                resume::create_private(temp.path(), &output)?
            }
        } else {
            std::fs::create_dir_all(output.parent().unwrap()).map_err(|e| e.to_string())?;
            File::create(&output).map_err(|e| e.to_string())?
        };
        std::io::copy(
            &mut archive.by_name(&entry.path).map_err(|e| e.to_string())?,
            &mut out,
        )
        .map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
        drop(out);
        let agent_pin = (entry.path == agent::ARCHIVE)
            .then(|| agent::inspect_archive_file(&output))
            .transpose()?;
        if super::plugins::contracts::is_sqlite(&plugin_entries, &entry.path)
            || entry.path == agent::ARCHIVE
        {
            let db = rusqlite::Connection::open_with_flags(
                &output,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|e| format!("Invalid SQLite backup: {e}"))?;
            let check: String = db
                .query_row("PRAGMA quick_check", [], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            if check != "ok" {
                return Err(format!("SQLite backup check failed: {check}"));
            }
            if let Some(pin) = agent_pin {
                crate::orchestration::store::schema::verify_read_only_schema(&db)?;
                db.close().map_err(|(_, e)| e.to_string())?;
                pin.verify()?;
            }
        }
    }
    drop(agent_stage);
    let intent = RestoreIntent {
        resumed_staging: None,
        staged_at: super::model::now_ms(),
        manifest: manifest.clone(),
    };
    if agent::included(&manifest) {
        review::publish(app_data, temp, &intent, check_owner)?;
    } else {
        // Legacy restores do not require an Agent approval, but must
        // preserve an orphaned or concurrently published restore tree.
        review::publish(app_data, temp, &intent, || Ok(()))?;
    }
    Ok(StageRestoreResult {
        manifest,
        restart_required: true,
        message: "Backup verified and staged. Restart to restore.".into(),
    })
}
