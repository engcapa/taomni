//! These settings commands accept only the trusted local main shell. The
//! original ticket, not a renderer-selected path or arbitrary context, acts.
use super::*;
use crate::browser::service::scopes::privacy::{Outcome, Review, Selection, Targets};
#[tauri::command]
pub async fn browser_privacy_targets(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Targets, BrowserError> {
    let owner = trusted_shell(&app, &window)?;
    run(app, move |_, s| {
        let rt = &s.core.browser;
        rt.sync_generation();
        rt.privacy_targets(&owner)
    })
    .await
}
#[tauri::command]
pub async fn browser_privacy_review(
    app: AppHandle,
    window: WebviewWindow,
    selection: Selection,
) -> Result<Review, BrowserError> {
    let owner = trusted_shell(&app, &window)?;
    run(app, move |_, s| {
        let rt = &s.core.browser;
        rt.sync_generation();
        rt.privacy_review(&owner, selection)
    })
    .await
}
#[tauri::command]
pub async fn browser_privacy_apply(
    app: AppHandle,
    window: WebviewWindow,
    token: String,
    accept_broader: bool,
) -> Result<Outcome, BrowserError> {
    let owner = trusted_shell(&app, &window)?;
    run(app, move |a, s| {
        let rt = &s.core.browser;
        rt.sync_generation();
        rt.privacy_apply(Some(a), &owner, &token, accept_broader)
    })
    .await
}
