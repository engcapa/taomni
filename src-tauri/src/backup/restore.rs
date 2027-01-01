//! Restore staging; verification, paths and restart transaction have separate owners.
mod agent;
mod archive;
mod archive_review;
mod journal;
mod legacy_session;
#[cfg(test)]
mod mixed_tests;
mod paths;
mod rdp_pins;
mod resume;
pub(in crate::backup) mod review;
#[cfg(test)]
use archive_review::ArchiveReview;

use super::{legacy_browser, manifest::BackupManifest};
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
    stage_reviewed_restore_to_dir(app_data, path, password, None)
}

pub(super) fn stage_reviewed_restore_to_dir(
    app_data: &Path,
    path: &Path,
    password: Option<&str>,
    review_id: Option<&str>,
) -> Result<StageRestoreResult, String> {
    let (manifest, archive) = verified_archive(path, password)?;
    archive_review::require_match(&manifest, review_id)?;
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
    // The entire archive, including the retired identity payload, was checked
    // above. Do not create a staging tree, generation or restart for a no-op.
    let excluded = legacy_browser::contains_portable(&manifest);
    if excluded && manifest.files.len() == 1 {
        return Ok(StageRestoreResult {
            manifest,
            restart_required: false,
            message: "Backup verified. Legacy Browser data was not imported. No files changed."
                .into(),
        });
    }
    if agent::included(&manifest) {
        agent::prepare_profile(app_data)?;
        agent::check_safety_copy(app_data)?;
    } else {
        std::fs::create_dir_all(app_data).map_err(|e| e.to_string())?;
    }
    let temp = crate::orchestration::store::snapshot::temporary(app_data, ".restore-verify-")?;
    let agent_stage = agent::prepare_staging(app_data, temp.path(), &manifest)?;
    // Verification above covered every member. Keep the original inventory
    // visible to the user. Only the application subset crosses the restart.
    let mut applying = manifest.clone();
    if excluded {
        applying
            .files
            .retain(|entry| entry.path != legacy_browser::MEMBER);
    }
    for entry in &mut applying.files {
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
        if excluded && entry.path == legacy_session::MEMBER {
            *entry = legacy_session::sanitize_private_copy(&output, entry)?;
        }
    }
    drop(agent_stage);
    let intent = RestoreIntent {
        resumed_staging: None,
        staged_at: super::model::now_ms(),
        manifest: applying,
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
        message: if excluded {
            "Backup verified and staged. Legacy Browser data was not imported. Restart to restore the other files.".into()
        } else {
            "Backup verified and staged. Restart to restore.".into()
        },
    })
}
