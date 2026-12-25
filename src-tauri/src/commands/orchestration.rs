//! Desktop Tauri IPC entry points for the orchestration runtime (§3.2).

use crate::orchestration::contract::{
    AuthenticatedPrincipal, OrchestrationRequest, OrchestrationResponse, SubscriptionSnapshot,
};
use crate::orchestration::store::now_ms;
use crate::state::AppState;
use tauri::{Emitter, State, WebviewWindow};

#[tauri::command]
pub async fn orchestration_request(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: OrchestrationRequest,
) -> Result<OrchestrationResponse, String> {
    let principal = AuthenticatedPrincipal::desktop_human(window.label(), now_ms());
    let service = state.core.orchestration.service().clone();
    let response =
        tauri::async_runtime::spawn_blocking(move || service.execute(&principal, request))
            .await
            .map_err(|e| e.to_string())?;
    if response.ok {
        if let Some(ref seq) = response.seq {
            let _ = window.emit("orchestration:event", seq);
        }
    }
    Ok(response)
}

#[tauri::command]
pub async fn orchestration_subscribe(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<SubscriptionSnapshot, String> {
    state
        .core
        .orchestration
        .subscribe(window.label())
        .map_err(|e| serde_json::to_string(&e).unwrap_or(e.message_key))
}

#[tauri::command]
pub async fn orchestration_unsubscribe(
    window: WebviewWindow,
    state: State<'_, AppState>,
    subscription_id: String,
) -> Result<bool, String> {
    Ok(state
        .core
        .orchestration
        .service()
        .unsubscribe_window(&subscription_id, window.label()))
}

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        "orchestration_request" | "orchestration_subscribe" | "orchestration_unsubscribe"
    )
}

pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::commands::orchestration::orchestration_request,
        crate::commands::orchestration::orchestration_subscribe,
        crate::commands::orchestration::orchestration_unsubscribe,
    ];
    handler(invoke)
}
