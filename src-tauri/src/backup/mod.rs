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
pub use restore::review::Inspection as BackupInspection;
pub use restore::review::previous::{InspectReply, PreviousRequest};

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
    window: tauri::WebviewWindow,
    app: AppHandle,
    path: String,
    password: Option<String>,
    withdraw_agent_review: Option<String>,
    agent_previous: Option<PreviousRequest>,
) -> Result<Option<InspectReply>, String> {
    let owner = restore::review::Origin::capture(&app, &window);
    if let Some(request) = agent_previous {
        return restore::review::previous::inspect(
            app,
            window,
            owner,
            request,
            &path,
            password.is_some(),
            withdraw_agent_review.is_some(),
        )
        .await;
    }
    if let Some(token) = withdraw_agent_review {
        if password.is_some() {
            return Err("AGENT_RESTORE_REVIEW_CHANGED".into());
        }
        app.state::<scheduler::BackupCoordinator>()
            .agent_reviews
            .withdraw(&owner, std::path::Path::new(&path), &token)?;
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let coordinator = app.state::<scheduler::BackupCoordinator>();
        let _operation = coordinator.operation.lock().map_err(|e| e.to_string())?;
        let _process_operation = coordination::BackupProcessLock::acquire(&app)?;
        let p = PathBuf::from(path);
        coordinator
            .agent_reviews
            .inspect(
                &crate::resolved_app_data_dir(&app)?,
                &p,
                password.as_deref(),
                &owner,
                || restore::review::Origin::capture(&app, &window),
            )
            .map(InspectReply::Archive)
            .map(Some)
    })
    .await
    .map_err(|e| format!("inspect task join error: {e}"))?
}

/// Verify and stage a backup archive for restart restoration.
#[tauri::command]
pub async fn backup_stage_restore(
    window: tauri::WebviewWindow,
    app: AppHandle,
    path: String,
    password: Option<String>,
    vault_password: Option<String>,
    review_id: Option<String>,
    agent_restore_review: Option<String>,
    agent_staging_recovery: Option<String>,
) -> Result<StageRestoreResult, String> {
    let owner = restore::review::Origin::capture(&app, &window);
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
        let service = state.core.orchestration.service();
        let get_current = || restore::review::Origin::capture(&app, &window);
        let permit = || {
            service
                .agent_restore_guard(owner.vault_epoch)
                .map_err(|_| "AGENT_RESTORE_REVIEW_CHANGED".to_string())
        };
        let data = crate::resolved_app_data_dir(&app)?;
        if let Some(confirmation) = agent_staging_recovery {
            let original = agent_restore_review
                .as_deref()
                .ok_or("AGENT_RESTORE_REVIEW_CHANGED")?;
            return coordinator.agent_reviews.resume(
                &data,
                &p,
                password.as_deref(),
                review_id.as_deref(),
                (original, &confirmation),
                &owner,
                get_current,
                permit,
            );
        }
        coordinator.agent_reviews.stage(
            &data,
            &p,
            password.as_deref(),
            review_id.as_deref(),
            agent_restore_review.as_deref(),
            &owner,
            get_current,
            permit,
        )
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
