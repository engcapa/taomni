//! Dedicated, owner-only desktop IPC. Never routed from a worker or a generic domain call.
use super::{AppState, State, WebviewWindow};
use crate::orchestration::local_notice;

#[tauri::command]
pub(crate) async fn orchestration_local_notice(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: local_notice::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    local_notice::execute(owner, window, state.core.vault.clone(), request)
        .await
        .map_err(|_| "orch.error.taskNoticeUnavailable".into())
}
