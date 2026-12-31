mod archive_writer;
pub mod batch;
pub mod cache;
pub mod commands;
pub mod control;
pub(crate) mod coordination;
pub mod credentials;
pub mod crypto;
pub mod engine;
pub mod failure;
pub mod feishu;
mod job_lifecycle;
pub mod jobs;
pub(crate) mod legacy_browser;
mod local_jobs;
mod mail_snapshot;
pub mod manifest;
pub mod model;
pub mod network;
pub mod plugins;
pub mod policy;
mod protected_snapshot;
pub mod provider;
pub mod qa;
pub mod range;
pub mod restore;
pub mod scheduler;
mod server_configs;
pub mod settings;
pub mod settings_model;
pub(crate) mod snapshot_context;
pub mod source;
pub mod transfer;
pub mod worker;

#[cfg(test)]
mod compat_tests;
#[cfg(test)]
mod generation_tests;
#[cfg(test)]
mod protected_snapshot_tests;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod tests;

use crate::{atomic_replace, state::AppState};
pub use engine::{BackupCustomOptions, BackupEntryInfo, BackupResult};
pub use manifest::BackupManifest;
pub use policy::BackupPolicy;
pub use restore::StageRestoreResult;

#[cfg(all(test, feature = "qa-release-trust-gates"))]
pub(crate) use archive_writer::pack_staged_archive_with_plugins;
#[cfg(all(test, feature = "qa-release-trust-gates"))]
pub(crate) use protected_snapshot::stage_with_plugins as stage_protected_backup;

use std::path::PathBuf;
use tauri::{AppHandle, Manager};

/// Create a new backup archive.
#[tauri::command]
pub async fn backup_create(
    app: AppHandle,
    scope: String,
    custom_options: Option<BackupCustomOptions>,
    target_path: Option<String>,
    password: Option<String>,
) -> Result<BackupResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        engine::create_backup(&state, &app, &scope, custom_options, target_path, password)
    })
    .await
    .map_err(|e| format!("backup task join error: {e}"))?
}

/// Inspect a backup archive and return its manifest.
#[tauri::command]
pub async fn backup_inspect(
    app: AppHandle,
    path: String,
    password: Option<String>,
) -> Result<restore::ArchiveReview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<scheduler::BackupCoordinator>();
        let _operation = coordinator.operation.lock().map_err(|e| e.to_string())?;
        let _process_operation = coordination::BackupProcessLock::acquire(&app)?;
        let p = PathBuf::from(path);
        restore::ArchiveReview::inspect(&p, password.as_deref())
    })
    .await
    .map_err(|e| format!("inspect task join error: {e}"))?
}

/// Verify and stage a backup archive for restart restoration.
#[tauri::command]
pub async fn backup_stage_restore(
    app: AppHandle,
    path: String,
    password: Option<String>,
    vault_password: Option<String>,
    review_id: Option<String>,
) -> Result<StageRestoreResult, String> {
    let vault_password = vault_password.map(zeroize::Zeroizing::new);
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<scheduler::BackupCoordinator>();
        let _operation = coordinator.operation.lock().map_err(|e| e.to_string())?;
        let _process_operation = coordination::BackupProcessLock::acquire(&app)?;
        let state = app.state::<AppState>();
        state.plugins.verify_restore_password(
            &state.core.vault,
            vault_password.as_deref().map(String::as_str),
        )?;
        let p = PathBuf::from(path);
        // Older direct restore callers have no preceding interactive review.
        // Settings binds the exact reviewed inventory to this invocation.
        if let Some(review_id) = review_id.as_deref() {
            restore::stage_reviewed_restore_to_dir(
                &crate::resolved_app_data_dir(&app)?,
                &p,
                password.as_deref(),
                Some(review_id),
            )
        } else {
            restore::stage_restore(&app, &p, password.as_deref())
        }
    })
    .await
    .map_err(|e| format!("stage restore join error: {e}"))?
}

/// Get the current backup policy.
#[tauri::command]
pub async fn backup_get_policy(app: AppHandle) -> Result<BackupPolicy, String> {
    policy::load_policy_result(&app)
}

/// Update and save the backup policy.
#[tauri::command]
pub async fn backup_set_policy(app: AppHandle, mut policy: BackupPolicy) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<scheduler::BackupCoordinator>();
        let _operation = coordinator.operation.lock().map_err(|e| e.to_string())?;
        let _process_operation = coordination::BackupProcessLock::acquire(&app)?;
        // Settings may still hold the timestamp from before a background backup.
        // Only a successful backup is allowed to update this backend-owned value.
        let current = policy::load_policy(&app);
        policy.last_backup_at = current.last_backup_at;
        policy.settings_revision = current.settings_revision.saturating_add(1);
        policy::save_policy(&app, &policy)
    })
    .await
    .map_err(|e| format!("save backup policy task join error: {e}"))?
}

/// List all backup entries in the effective backup directory.
#[tauri::command]
pub async fn backup_list_history(app: AppHandle) -> Result<Vec<BackupEntryInfo>, String> {
    let pol = policy::load_policy(&app);
    let dir = policy::resolve_backup_dir(&app, &pol);
    engine::list_backups(&dir)
}

/// Delete a specific backup item from the effective backup directory.
#[tauri::command]
pub async fn backup_delete_item(app: AppHandle, file_name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<scheduler::BackupCoordinator>();
        let _operation = coordinator.operation.lock().map_err(|e| e.to_string())?;
        let _process_operation = coordination::BackupProcessLock::acquire(&app)?;
        let pol = policy::load_policy(&app);
        let dir = policy::resolve_backup_dir(&app, &pol);
        engine::delete_backup_item(&dir, &file_name)
    })
    .await
    .map_err(|e| format!("delete backup task join error: {e}"))?
}

/// Get the system default backup directory path as string.
#[tauri::command]
pub async fn backup_get_default_dir(app: AppHandle) -> Result<String, String> {
    let def = policy::default_backup_dir(&app);
    Ok(def.to_string_lossy().into_owned())
}
