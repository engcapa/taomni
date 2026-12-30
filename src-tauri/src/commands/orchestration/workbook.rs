//! A single independent desktop operation. No CLI, Worker or remote action.
use super::{AppState, State, WebviewWindow};

#[tauri::command]
pub(crate) async fn orchestration_local_workbook(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::local_workbook::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::local_workbook::execute(owner, window, request)
        .await
        .map_err(|_| "orch.error.workbookUnavailable".into())
}
