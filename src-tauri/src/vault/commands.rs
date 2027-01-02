//! IPC owns asynchronous router refresh; password transitions run off the UI
//! thread and share the registry's retryable admission/revocation coordinator.
use super::{
    ERR_VAULT_ENTRY_PROTECTED, Vault, VaultPutResult, VaultStatus, db, is_protected_entry,
};
use crate::{plugin::PluginRegistry, state::AppState};
use tauri::State;
use zeroize::Zeroizing;

async fn transition(
    state: &AppState,
    action: impl FnOnce(&PluginRegistry, &Vault) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let plugins = state.plugins.clone();
    let vault = state.core.vault.clone();
    tauri::async_runtime::spawn_blocking(move || action(&plugins, &vault))
        .await
        .map_err(|error| error.to_string())?
}

async fn rebuild_router(state: &AppState) -> Result<(), String> {
    let cfg = state.legacy.ai_ctx.read().await.config.clone();
    let llm = {
        let db = state
            .core
            .db
            .lock()
            .map_err(|_| "session database is unavailable".to_string())?;
        crate::llm::router::build_router_from_ai_with_proxy_db(
            &cfg,
            Some(state.core.vault.as_ref()),
            Some(&db),
        )
    };
    state.legacy.ai_ctx.write().await.replace_router(llm);
    Ok(())
}

#[tauri::command]
pub async fn vault_status(state: State<'_, AppState>) -> Result<VaultStatus, String> {
    state.core.vault.status()
}

#[tauri::command]
pub async fn vault_init(master_password: String, state: State<'_, AppState>) -> Result<(), String> {
    let service = state.core.orchestration.service().clone();
    let _orchestration_transition = service.vault_command_transition.lock().await;
    let password = Zeroizing::new(master_password);
    transition(&state, move |plugins, vault| {
        plugins.initialize_vault(vault, &password)
    })
    .await?;
    service.on_vault_unlocked();
    rebuild_router(&state).await
}

#[tauri::command]
pub async fn vault_unlock(
    master_password: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let service = state.core.orchestration.service().clone();
    let _orchestration_transition = service.vault_command_transition.lock().await;
    let password = Zeroizing::new(master_password);
    let _transition = state.core.vault_transition.lock().await;
    transition(&state, move |plugins, vault| {
        plugins.unlock_vault(vault, &password)
    })
    .await?;
    rebuild_router(&state).await?;
    crate::runtime::document_lifecycle::vault_unlocked(&state, &app);
    service.on_vault_unlocked();
    Ok(())
}

#[tauri::command]
pub async fn vault_lock(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let service = state.core.orchestration.service().clone();
    let _orchestration_transition = service.vault_command_transition.lock().await;
    let _transition = state.core.vault_transition.lock().await;
    // Hosts can take time to drain or reject the transition. In either case
    // local documents must stay covered until an explicit verified unlock.
    crate::runtime::document_lifecycle::vault_locked(&state, &app);
    // Close orchestration admission before physical lock starts. Waiting
    // mutations cannot enter during the UI/blocking-pool transition gap.
    let fence_service = service.clone();
    let fenced = tauri::async_runtime::spawn_blocking(move || {
        fence_service.on_vault_locked(crate::orchestration::store::now_ms())
    })
    .await
    .map_err(|error| error.to_string())?;
    // Even a failed durable cleanup must not prevent physical lock; the
    // orchestration service stays fail-closed and reports the failure.
    transition(&state, |plugins, vault| {
        // Drain approved pages and their short-lived profiles while the
        // local epoch already vetoes new admissions. A failed or absent
        // reply never substitutes for confirmed shutdown in lock_vault.
        let _routes = crate::links::page::route_guard().ok();
        if plugins.browser_host_running() && plugins.browser_policy_supported() {
            let _ = plugins.invoke(
                "tao-browser",
                "browser/openPage",
                serde_json::json!({"intent":"retireVault"}),
            );
        }
        plugins.lock_vault(vault)
    })
    .await?;
    if let Ok(mut auth) = state.legacy.mobile.auth.lock() {
        auth.clear_all_person_verifications();
    }
    state.legacy.mobile.devices_changed.notify_waiters();
    crate::deepseek_app::cancel_all();
    rebuild_router(&state).await?;
    fenced.map(|_| ()).map_err(|error| error.message_key)
}

#[tauri::command]
pub async fn vault_change_master(
    old_password: String,
    new_password: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let service = state.core.orchestration.service().clone();
    let _orchestration_transition = service.vault_command_transition.lock().await;
    let old = Zeroizing::new(old_password);
    let new = Zeroizing::new(new_password);
    transition(&state, move |plugins, vault| {
        plugins.change_vault_master(vault, &old, &new)
    })
    .await?;
    rebuild_router(&state).await
}

#[tauri::command]
pub async fn vault_put(
    kind: String,
    label: String,
    plaintext: String,
    state: State<'_, AppState>,
) -> Result<VaultPutResult, String> {
    state.core.vault.put(&kind, &label, &plaintext)
}

#[tauri::command]
pub async fn vault_update(
    app: tauri::AppHandle,
    id: String,
    plaintext: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _publication = crate::links::page::before_credential_write(&state, &app, &id)?;
    state.core.vault.update(&id, &plaintext)
}

#[tauri::command]
pub async fn vault_delete(
    id: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if is_protected_entry(&id) {
        return Err(ERR_VAULT_ENTRY_PROTECTED.to_string());
    }
    let _publication = crate::links::page::before_credential_write(&state, &app, &id)?;
    state.core.vault.delete(&id)
}

#[tauri::command]
pub async fn vault_list(state: State<'_, AppState>) -> Result<Vec<db::EntrySummary>, String> {
    state.core.vault.list()
}
