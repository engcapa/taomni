//! Feishu credentials and refresh. Authorization ownership lives in auth_session.
pub use super::auth_service::{start, start_storage};
pub use super::auth_session::{Authorizations, cancel, forget, initialize, sessions, terminal};
use super::device_flow::{self, FlowClient};
use crate::backup::{
    control,
    credentials::{self, ConnectionSecrets},
    model::*,
};
use std::{
    fs::{File, OpenOptions, TryLockError},
    time::Duration,
};
use tauri::Emitter;
use tokio_util::sync::CancellationToken;
pub fn required_scopes() -> &'static str {
    device_flow::SCOPES
}
pub fn connected(secrets: &ConnectionSecrets) -> bool {
    !secrets.refresh_in_flight
        && !secrets.authorization_required
        && !secrets.refresh_token.is_empty()
        && secrets.refresh_expires_at > now_ms()
        && device_flow::missing_scopes(&secrets.granted_scopes).is_empty()
}
fn connection(config: &ControlConfig, id: &str) -> Result<FeishuConnection, String> {
    config
        .connections
        .iter()
        .find(|c| c.id == id)
        .cloned()
        .ok_or_else(|| "Feishu connection not found".into())
}
pub(super) struct CredentialLock(File);
impl Drop for CredentialLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
pub(super) async fn lock(
    app: &tauri::AppHandle,
    id: &str,
    cancel: &CancellationToken,
) -> Result<CredentialLock, String> {
    if id != "initialization" {
        validate_id(id)?;
    }
    let dir = control::root(app)?.join("auth-locks");
    std::fs::create_dir_all(&dir).map_err(|_| "Cannot create Feishu connection lock directory")?;
    lock_file(&dir.join(format!("{id}.lock")), cancel).await
}

async fn lock_file(
    path: &std::path::Path,
    cancel: &CancellationToken,
) -> Result<CredentialLock, String> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "Cannot open Feishu connection lock")?;
    loop {
        if cancel.is_cancelled() {
            return Err(device_flow::CANCELLED.into());
        }
        match file.try_lock() {
            Ok(())=>return Ok(CredentialLock(file)),
            Err(TryLockError::WouldBlock)=>tokio::select!{_=cancel.cancelled()=>return Err(device_flow::CANCELLED.into()),_=tokio::time::sleep(Duration::from_millis(100))=>()},
            Err(_)=>return Err("Cannot lock Feishu credentials; close other Taomni instances using this profile and retry".into()),
        }
    }
}
pub async fn access_token(
    app: &tauri::AppHandle,
    target: &BackupTarget,
    client: &reqwest::Client,
    cancel: &CancellationToken,
) -> Result<String, String> {
    access_token_inner(
        app,
        target.connection_id.as_deref(),
        None,
        client,
        cancel,
        None,
    )
    .await
}

pub async fn access_token_after_rejection(
    app: &tauri::AppHandle,
    target: &BackupTarget,
    client: &reqwest::Client,
    cancel: &CancellationToken,
    rejected: &str,
) -> Result<String, String> {
    access_token_inner(
        app,
        target.connection_id.as_deref(),
        None,
        client,
        cancel,
        Some(rejected),
    )
    .await
}

fn invalidate_if_current(stored: &mut ConnectionSecrets, rejected: &str) -> bool {
    if stored.access_token != rejected || stored.refresh_in_flight || stored.authorization_required
    {
        return false;
    }
    stored.authorization_required = true;
    true
}

pub async fn require_authorization(
    app: &tauri::AppHandle,
    target: &BackupTarget,
    rejected: &str,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let id = target
        .connection_id
        .as_deref()
        .ok_or("Missing Feishu connection")?;
    let _lock = lock(app, id, cancel).await?;
    let profile = control::load(app)?.device.id;
    let mut stored = credentials::get_connection(&profile, id)?;
    // A delayed second 401 can arrive after storage refreshed or the user
    // reauthorized. Invalidate only the exact grant used for this request.
    if !invalidate_if_current(&mut stored, rejected) {
        return Ok(());
    }
    credentials::put_connection(&profile, id, &stored)?;
    let _ = app.emit("backup-connection-changed", id);
    Ok(())
}

pub(crate) async fn connection_token(
    app: &tauri::AppHandle,
    expected: &FeishuConnection,
    client: &reqwest::Client,
    cancel: &CancellationToken,
    rejected: Option<&str>,
) -> Result<String, String> {
    access_token_inner(
        app,
        Some(&expected.id),
        Some(expected),
        client,
        cancel,
        rejected,
    )
    .await
}

async fn access_token_inner(
    app: &tauri::AppHandle,
    id: Option<&str>,
    expected: Option<&FeishuConnection>,
    client: &reqwest::Client,
    cancel: &CancellationToken,
    rejected: Option<&str>,
) -> Result<String, String> {
    use crate::backup::failure::{self, FailureKind};
    let id = id.ok_or("Connect Feishu before using this backup target")?;
    let _lock = lock(app, id, cancel).await?;
    let config = control::load(app)?;
    let conn = connection(&config, id)?;
    if expected.is_some_and(|prior| {
        prior.app_id != conn.app_id
            || prior.account_id != conn.account_id
            || prior.tenant_key != conn.tenant_key
            || conn.account_id.is_empty()
    }) {
        return Err("Feishu identity changed. Reconnect the storage space.".into());
    }
    let mut stored = credentials::get_connection(&config.device.id, id)?;
    if !requires_refresh(&stored, rejected)? {
        return Ok(stored.access_token.clone());
    }
    if cancel.is_cancelled() {
        return Err(device_flow::CANCELLED.into());
    }
    let flow = FlowClient::for_app(client.clone(), app)?;
    stored.refresh_in_flight = true;
    credentials::put_connection(&config.device.id, id, &stored)?;
    match flow.refresh(&conn.app_id, &stored, cancel).await {
        Ok(mut refreshed) => {
            refreshed.app_id = conn.app_id;
            refreshed.app_secret = stored.app_secret.clone();
            credentials::put_connection(&config.device.id, id, &refreshed)?;
            if cancel.is_cancelled() {
                return Err(device_flow::CANCELLED.into());
            }
            Ok(refreshed.access_token.clone())
        }
        Err((error, uncertain)) => {
            if !uncertain {
                stored.refresh_in_flight = false;
                if failure::classify(&error) == FailureKind::Authorization {
                    stored.authorization_required = true;
                }
                credentials::put_connection(&config.device.id, id, &stored)?;
                let _ = app.emit("backup-connection-changed", id);
                return Err(error);
            }
            let _ = app.emit("backup-connection-changed", id);
            Err(failure::tagged(
                FailureKind::Authorization,
                &format!(
                    "{error}. Token refresh did not complete reliably; authorize Feishu again"
                ),
            ))
        }
    }
}

// Always evaluate the latest generation after taking the per-connection lock.
// A failed request carrying an old token cannot rotate the new one again.
fn requires_refresh(stored: &ConnectionSecrets, rejected: Option<&str>) -> Result<bool, String> {
    use crate::backup::failure::{self, FailureKind};
    if stored.authorization_required {
        return Err(failure::tagged(
            FailureKind::Authorization,
            "Feishu authorization is no longer valid; authorize again",
        ));
    }
    if stored.refresh_in_flight {
        return Err(failure::tagged(
            FailureKind::Authorization,
            "Previous Feishu token refresh was interrupted or uncertain; authorize again before backing up",
        ));
    }
    if !device_flow::missing_scopes(&stored.granted_scopes).is_empty() {
        return Err(failure::tagged(
            FailureKind::Authorization,
            "Authorize all Feishu backup permissions before using this target",
        ));
    }
    if !stored.access_token.is_empty()
        && stored.expires_at > now_ms() + 120_000
        && rejected != Some(stored.access_token.as_str())
    {
        return Ok(false);
    }
    if stored.refresh_token.is_empty() || stored.refresh_expires_at <= now_ms() {
        return Err(failure::tagged(
            FailureKind::Authorization,
            "Feishu authorization expired; connect the account again",
        ));
    }
    Ok(true)
}

#[cfg(test)]
mod shared_grant {
    use super::*;
    fn valid() -> ConnectionSecrets {
        let mut s = ConnectionSecrets::default();
        s.access_token = "current".into();
        s.refresh_token = "rotation".into();
        s.expires_at = now_ms() + 500_000;
        s.refresh_expires_at = now_ms() + 900_000;
        s.granted_scopes = required_scopes().into();
        s
    }

    #[test]
    fn a_delayed_backup_rejection_cannot_invalidate_the_new_storage_grant() {
        let mut stored = valid();
        assert!(!invalidate_if_current(&mut stored, "old"));
        assert!(!requires_refresh(&stored, None).unwrap());
        stored.refresh_in_flight = true;
        assert!(!invalidate_if_current(&mut stored, "current"));
        stored.refresh_in_flight = false;
        assert!(invalidate_if_current(&mut stored, "current"));
        assert!(requires_refresh(&stored, None).is_err());
    }

    #[test]
    fn no_replay_after_interruption_or_denied_scope() {
        let mut s = valid();
        assert!(!requires_refresh(&s, None).unwrap());
        s.refresh_in_flight = true;
        assert!(requires_refresh(&s, None).is_err());
        s.refresh_in_flight = false;
        s.granted_scopes = "offline_access".into();
        assert!(requires_refresh(&s, None).is_err());
        s = valid();
        s.authorization_required = true;
        assert!(requires_refresh(&s, None).is_err());
    }

    #[tokio::test]
    async fn backup_and_storage_rejected_together_share_one_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("same-grant.lock");
        let cancel = CancellationToken::new();
        let state = std::sync::Mutex::new(valid());
        let consumer = || async {
            let _lease = lock_file(&path, &cancel).await.unwrap();
            tokio::task::yield_now().await;
            let mut stored = state.lock().unwrap();
            if requires_refresh(&stored, Some("current")).unwrap() {
                stored.generation += 1;
                stored.access_token = "refreshed".into();
            }
            stored.generation
        };
        let result = tokio::join!(consumer(), consumer());
        assert_eq!(result, (1, 1));
        let _lock = lock_file(&path, &cancel).await.unwrap();
        cancel.cancel();
        assert!(lock_file(&path, &cancel).await.is_err());
    }
}
