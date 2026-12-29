//! The old Browser identity ledger remains inspectable and revocable.
//! New Mail requests must always pass through Core's separate profile review.
use super::*;
use crate::browser::service::scopes::module_access::ModuleRow;
use taomni_browser_routing::module_grants::Key;

pub(super) fn check_source(source: &str) -> Result<(), BrowserError> {
    if source == "mail-attachment" {
        return Err(policy("attachment-core-only"));
    }
    Ok(())
}

#[tauri::command]
pub async fn browser_module_grants(
    app: AppHandle,
    window: WebviewWindow,
    revoke: Option<Key>,
) -> Result<Vec<ModuleRow>, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("main-only"));
    }
    run(app, move |app, state| {
        if !main_shell_allowed(app, &window) {
            return Err(policy("main-only"));
        }
        let rt = &state.core.browser;
        rt.sync_generation();
        rt.module_grants("main", revoke.as_ref())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_browser_endpoint_no_longer_accepts_mail_grant_requests() {
        let error = check_source("mail-attachment").unwrap_err();
        assert_eq!(error.code, ErrorCode::PolicyDenied);
        assert_eq!(error.detail_id.as_deref(), Some("attachment-core-only"));
        for source in ["local", "workspace", "remote-temp"] {
            assert!(check_source(source).is_ok());
        }
    }
}
