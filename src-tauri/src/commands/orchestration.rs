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
    // R3-15: Preserve Settings proxy resolution errors instead of swallowing them with `.ok()`!
    let resolved_settings_proxy: Result<Option<String>, String> =
        if request.command == "usage.pricing_refresh" {
            crate::proxy::resolve_default(&state).map(|opt| opt.map(|p| p.to_url()))
        } else {
            Ok(None)
        };
    let service = state.core.orchestration.service().clone();
    let response = tauri::async_runtime::spawn_blocking(move || {
        service.execute_with_settings_proxy(&principal, request, resolved_settings_proxy)
    })
    .await
    .map_err(|e| e.to_string())?;
    // Only committed mutation events forwarded by `orchestration_subscribe` emit
    // `orchestration:event`; read-only requests (such as `events.since`) must never
    // trigger a self-feeding notification loop (CR-03).
    Ok(response)
}

#[tauri::command]
pub async fn orchestration_subscribe(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<SubscriptionSnapshot, String> {
    let snapshot = state
        .core
        .orchestration
        .subscribe(window.label())
        .map_err(|e| serde_json::to_string(&e).unwrap_or(e.message_key))?;
    let service = state.core.orchestration.service().clone();
    let sub_id = snapshot.subscription_id.clone();
    let expected_gen = snapshot.generation.clone();
    let mut rx = service.event_receiver();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if !service.has_subscription(&sub_id) {
                        break;
                    }
                    if event.generation == expected_gen {
                        let _ = window.emit(
                            "orchestration:event",
                            serde_json::json!({
                                "generation": event.generation,
                                "seq": event.seq,
                                "eventType": event.event_type
                            }),
                        );
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if !service.has_subscription(&sub_id) {
                        break;
                    }
                    let _ = window.emit(
                        "orchestration:event",
                        serde_json::json!({
                            "generation": expected_gen,
                            "resync": true
                        }),
                    );
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(snapshot)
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
