//! Transfer delivery and acknowledgment for the caller's authenticated shell.
use super::{AppHandle, AppState, BrowserError, Manager, WebviewWindow, trusted_shell};

#[tauri::command]
pub async fn browser_transfer_close_receipt(
    app: AppHandle,
    window: WebviewWindow,
    transfer_id: String,
    lease_id: String,
    epoch: u64,
    source_group_id: String,
) -> Result<Option<serde_json::Value>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    Ok(app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .and_then(|service| {
            service.pending_source_close_receipt(
                &label,
                &transfer_id,
                &lease_id,
                epoch,
                &source_group_id,
            )
        }))
}

#[tauri::command]
pub async fn browser_transfer_ack(
    app: AppHandle,
    window: WebviewWindow,
    transfer_id: String,
    lease_id: String,
    epoch: u64,
    drafts: std::collections::HashMap<String, String>,
) -> Result<bool, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    Ok(app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .is_some_and(|service| {
            service.acknowledge_transfer(&label, &transfer_id, &lease_id, epoch, drafts)
        }))
}

#[tauri::command]
pub async fn browser_transfer_take(
    app: AppHandle,
    window: WebviewWindow,
    transfer_id: String,
    lease_id: String,
    epoch: u64,
) -> Result<Option<std::collections::HashMap<String, String>>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    Ok(app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .and_then(|service| service.take_transfer_drafts(&label, &lease_id, epoch, &transfer_id)))
}
