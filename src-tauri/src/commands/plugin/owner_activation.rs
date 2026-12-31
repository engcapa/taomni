//! Independent owner-only command. A renderer cannot supply a host RPC,
//! installation path, archive, destination or arbitrary enabled switch.
use super::{AppState, State, Value};
use crate::orchestration::plugin_activation;

#[tauri::command]
pub(crate) async fn plugin_owner_activation(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    request: plugin_activation::Request,
) -> Result<Value, String> {
    const UNAVAILABLE: &str = "orch.error.moduleActivationUnavailable";
    let registry = state.plugins.clone();
    let service = state.core.orchestration.service().clone();
    let vault = state.core.vault.clone();
    let call = plugin_activation::capture(service, registry, window, request)
        .map_err(|_| UNAVAILABLE.to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        call.execute(&vault).map_err(|_| UNAVAILABLE.to_owned())
    })
    .await
    .map_err(|_| UNAVAILABLE.to_owned())?
}
