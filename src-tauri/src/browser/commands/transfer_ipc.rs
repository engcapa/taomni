//! Transfer delivery and acknowledgment for the caller's authenticated shell.
use super::handoff_observation::{self, Fact, Intake};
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
            let with_drafts = !drafts.is_empty();
            let accepted =
                service.acknowledge_transfer(&label, &transfer_id, &lease_id, epoch, drafts);
            if cfg!(target_os = "windows")
                && !service.paths.private_browser()
                && !service.paths.remote_browser()
            {
                handoff_observation::record(
                    app.config().identifier == crate::QA_APP_ID,
                    &label,
                    Fact::Ack {
                        with_drafts,
                        accepted,
                    },
                );
            }
            accepted
        }))
}

#[tauri::command]
pub async fn browser_retire_empty_main(
    app: AppHandle,
    window: WebviewWindow,
    group_id: String,
    lease_id: String,
    epoch: u64,
) -> Result<bool, BrowserError> {
    if trusted_shell(&app, &window)? != "main" {
        return Err(super::policy("main-only"));
    }
    super::run(app, move |_, state| {
        state
            .core
            .browser
            .retire_empty_main(&lease_id, epoch, &group_id)
    })
    .await
}

#[tauri::command]
pub async fn browser_transfer_pending(
    app: AppHandle,
    window: WebviewWindow,
    group_id: String,
    tab_id: String,
    lease_id: String,
    epoch: u64,
) -> Result<Option<String>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    Ok(app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .and_then(|service| {
            service.pending_address_transfer(&label, &lease_id, epoch, &group_id, &tab_id)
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
        .and_then(|service| {
            let original = service.take_transfer_drafts(&label, &lease_id, epoch, &transfer_id);
            if cfg!(target_os = "windows")
                && !service.paths.private_browser()
                && !service.paths.remote_browser()
            {
                let kind = Intake::from_take(original.as_ref().map(|drafts| !drafts.is_empty()));
                handoff_observation::record(
                    app.config().identifier == crate::QA_APP_ID,
                    &label,
                    Fact::Take(kind),
                );
            }
            original
        }))
}
