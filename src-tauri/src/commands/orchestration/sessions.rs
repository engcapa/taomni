//! Dedicated worker operations keep their existing main-window IPC names.
use super::{AppState, State, WebviewWindow};

#[tauri::command]
pub(crate) async fn orchestration_database_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_storage_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_storage(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_remote_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_remote(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_note_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_notes(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.noteSessionUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_workspace_job(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_workspace(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.workspaceJobUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_local_chat(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_chat(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.localChatUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_browser_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_web(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.browserSessionUnavailable".into())
}
