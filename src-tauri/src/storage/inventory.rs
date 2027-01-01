//! Settings-only migration hints. The full review is always recalculated at
//! pairing time and again inside the owner's confirmation transaction.
use super::*;

pub(super) async fn inventory(app: &AppHandle) -> Result<Value, String> {
    let handle = app.clone();
    let notes = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<crate::state::AppState>();
        let db = state.core.notes_db.lock().map_err(|_| "LOCAL_IO")?;
        db.query_row("SELECT COUNT(*) FROM notes", [], |r| r.get::<_, i64>(0))
            .map_err(|_| "LOCAL_IO")
    })
    .await
    .map_err(|_| "LOCAL_IO")??;
    let snapshot = crate::mfa::commands::mfa_list(app.state()).await;
    let (totp, excluded, error) = match snapshot {
        Ok(snapshot) => {
            let totp = snapshot
                .accounts
                .iter()
                .filter(|a| a.kind == taomni_mfa_api::OtpKind::Totp)
                .count();
            (Some(totp), Some(snapshot.accounts.len() - totp), None)
        }
        Err(error) => {
            let issue = match error.as_str() {
                "VAULT_LOCKED" => "VAULT_LOCKED",
                taomni_mfa_api::LEGACY_MIGRATION_REQUIRED => {
                    taomni_mfa_api::LEGACY_MIGRATION_REQUIRED
                }
                _ => "MFA_UNAVAILABLE",
            };
            (None, None, Some(issue))
        }
    };
    Ok(json!({"notes":notes, "totp":totp, "excluded":excluded, "error":error}))
}
