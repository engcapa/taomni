use super::{Core, ListenerConfig, MobileRuntime};
use crate::state::AppState;
use serde_json::{Value, json};
use tauri::State;

mod listener_status;

async fn status(runtime: &MobileRuntime) -> Result<Value, String> {
    let running = runtime.lifecycle.lock().await;
    let address = running
        .as_ref()
        .and_then(|r| listener_status::active_address(&r.address, &r.task));
    let auth = runtime.auth.lock().map_err(|_| "auth_unavailable")?;
    Ok(json!({"enabled":address.is_some(),
        "allow_open_sessions":runtime.open_requests.allowed(),
        "allow_screen_capture":runtime.desktop.screen_allowed(),
        "address":address, "failed_attempts":auth.failed_attempts,
        "devices":auth.devices.iter().map(|d| json!({"device_id":d.device_id,"label":d.label,"origin":d.origin,"created_at":d.created_at,"last_used_at":d.last_used_at,"capabilities":d.capabilities,"person_verified_at":d.person_verified_at})).collect::<Vec<_>>() }))
}
#[tauri::command]
pub async fn mobile_status(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    // Settings shows the opt-ins before the service ever starts.
    if let Ok(data) = crate::resolved_app_data_dir(&app) {
        state.legacy.mobile.open_requests.ensure_loaded(&data);
        state.legacy.mobile.desktop.ensure_loaded(&data);
    }
    status(&state.legacy.mobile).await
}
#[tauri::command]
pub fn mobile_set_screen_capture(
    enabled: bool,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let data = crate::resolved_app_data_dir(&app)?;
    state
        .legacy
        .mobile
        .desktop
        .set_screen_allowed(&data, enabled)?;
    Ok(enabled)
}
#[tauri::command]
pub async fn mobile_start(
    lan: bool,
    port: u16,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    state
        .legacy
        .mobile
        .start(
            Core::Desktop(app.clone()),
            crate::resolved_app_data_dir(&app)?,
            lan,
            port,
        )
        .await?;
    status(&state.legacy.mobile).await
}
#[tauri::command]
pub async fn mobile_stop(state: State<'_, AppState>) -> Result<Value, String> {
    state.legacy.mobile.stop().await;
    status(&state.legacy.mobile).await
}
#[tauri::command]
pub async fn mobile_listener_get(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<ListenerConfig, String> {
    state
        .legacy
        .mobile
        .listener_config(&crate::resolved_app_data_dir(&app)?)
        .await
}
#[tauri::command]
pub async fn mobile_listener_save(
    config: ListenerConfig,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<ListenerConfig, String> {
    state
        .legacy
        .mobile
        .save_listener_config(&crate::resolved_app_data_dir(&app)?, config)
        .await
}
#[tauri::command]
pub async fn mobile_pairing_code(state: State<'_, AppState>) -> Result<String, String> {
    if !state
        .legacy
        .mobile
        .lifecycle
        .lock()
        .await
        .as_ref()
        .is_some_and(|r| !r.task.is_finished())
    {
        return Err("service_disabled".into());
    }
    Ok(state
        .legacy
        .mobile
        .auth
        .lock()
        .map_err(|_| "auth_unavailable")?
        .pairing_code())
}
#[tauri::command]
pub fn mobile_revoke(device_id: String, state: State<'_, AppState>) -> Result<(), String> {
    let mut auth = state
        .legacy
        .mobile
        .auth
        .lock()
        .map_err(|_| "auth_unavailable")?;
    auth.revoke(&device_id)?;
    cancel_handover_receipts(&state, &device_id);
    drop(auth);
    state
        .legacy
        .mobile
        .open_requests
        .cancel_pending(Some(&device_id));
    state.legacy.mobile.devices_changed.notify_waiters();
    Ok(())
}

/// Grant or update fine-grained orchestration capabilities (`observe`, `reply`, `approve`, `operate`)
/// for a paired mobile device from the trusted desktop owner (CR-14 / TASK-19a).
#[tauri::command]
pub fn mobile_device_set_capabilities(
    device_id: String,
    capabilities: super::auth::DeviceCapabilities,
    state: State<'_, AppState>,
) -> Result<super::auth::DeviceCapabilities, String> {
    let mut auth = state
        .legacy
        .mobile
        .auth
        .lock()
        .map_err(|_| "auth_unavailable")?;
    auth.set_capabilities(&device_id, capabilities)?;
    if !capabilities.operate || !capabilities.observe {
        cancel_handover_receipts(&state, &device_id);
    } else if let Some(epoch) = auth.handover_epoch(&device_id) {
        // Retry lost cleanup on regrant. New offers also retry after restart.
        if state
            .core
            .orchestration
            .service()
            .commit(|store| {
                store.revoke_stale_handovers(
                    &device_id,
                    Some(epoch),
                    crate::orchestration::store::now_ms(),
                )
            })
            .is_err()
        {
            tracing::warn!("Old transfer receipts remain fenced by device epoch");
        }
    }
    drop(auth);
    state.legacy.mobile.devices_changed.notify_waiters();
    Ok(capabilities)
}

// Device revocation must not depend on the orchestration database being healthy.
fn cancel_handover_receipts(state: &AppState, device: &str) {
    if state
        .core
        .orchestration
        .service()
        .commit(|store| {
            store.revoke_mobile_handovers(device, crate::orchestration::store::now_ms())
        })
        .is_err()
    {
        tracing::warn!(
            "Mobile transfer receipt revocation deferred; device authority has been revoked"
        );
    }
}

/// Issue a single-use, 60-second desktop human verification challenge bound to `device_id` (R3-05).
/// Requires Vault to be unlocked on the desktop host before issuing.
#[tauri::command]
pub fn mobile_device_begin_person_verify(
    device_id: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if state.core.orchestration.service().is_vault_locked() {
        return Err("vault_locked".into());
    }
    state
        .legacy
        .mobile
        .auth
        .lock()
        .map_err(|_| "auth_unavailable")?
        .issue_person_verification_challenge(&device_id)
}

/// Complete explicit desktop human person verification by consuming the bound single-use challenge
/// while Vault is unlocked so `person_only` approvals are admitted within the 300s window (R3-05).
#[tauri::command]
pub fn mobile_device_verify_person(
    device_id: String,
    challenge_code: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    if state.core.orchestration.service().is_vault_locked() {
        return Err("vault_locked".into());
    }
    state
        .legacy
        .mobile
        .auth
        .lock()
        .map_err(|_| "auth_unavailable")?
        .confirm_person_verification(&device_id, &challenge_code)?;
    state.legacy.mobile.devices_changed.notify_waiters();
    Ok(true)
}
