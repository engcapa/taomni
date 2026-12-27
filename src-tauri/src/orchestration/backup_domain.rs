//! Restricted orchestration backup status and approved snapshot execution.
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::dispatch_cmd::DispatchHostContext;
use super::domain_auth::{
    authorize_domain_action, is_desktop_human, recheck_before_effect, require_approval_for_action,
};
use super::policy::{GrantScope, SensitivityLabel};
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn backup_status(dir: &std::path::Path) -> Result<Value, OrchestrationError> {
    use std::fs::{self, Metadata};
    use std::io::ErrorKind;
    let unavailable = || {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.backupStatusUnavailable",
        )
    };
    let inspect = |path: &std::path::Path| -> Result<Option<Metadata>, OrchestrationError> {
        match fs::symlink_metadata(path) {
            Ok(meta) => Ok(Some(meta)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(_) => Err(unavailable()),
        }
    };
    let db = inspect(&dir.join("orchestration.db"))?;
    if db.as_ref().is_some_and(|m| !m.is_file()) {
        return Err(unavailable());
    }
    let backups = dir.join("backups");
    let mut count = 0_u64;
    let mut scanned = 0_u64;
    if let Some(meta) = inspect(&backups)? {
        if !meta.is_dir() {
            return Err(unavailable());
        }
        for entry in fs::read_dir(&backups).map_err(|_| unavailable())? {
            let entry = entry.map_err(|_| unavailable())?;
            scanned += 1;
            if scanned > 10_000 {
                return Err(OrchestrationError::new(
                    ErrorCode::OutputBlocked,
                    false,
                    "orch.error.outputTooLarge",
                ));
            }
            if entry.path().extension() == Some("db".as_ref()) {
                // A regular named artifact can be counted, but not declared
                // verified or restorable purely from its presence.
                if !entry.file_type().map_err(|_| unavailable())?.is_file() {
                    return Err(unavailable());
                }
                count += 1;
            }
        }
    }
    Ok(
        json!({"action":"backup.status", "dbExists":db.is_some(), "dbBytes":db.map_or(0,|m|m.len()), "backupCount":count}),
    )
}

pub(super) fn execute_backup_action(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    action: &str,
    grant: &GrantScope,
    host: &DispatchHostContext,
    now: i64,
    approval_id: Option<&str>,
) -> Result<Value, OrchestrationError> {
    match action {
        "backup.status" => {
            authorize_domain_action(
                store,
                grant,
                "backup.status",
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            let dir = host.data_dir.as_ref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.backupDirUnavailable",
                )
            })?;
            backup_status(dir)
        }
        "backup.trigger" => {
            authorize_domain_action(
                store,
                grant,
                "backup.trigger",
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            let dir = host.data_dir.as_ref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.backupDirUnavailable",
                )
            })?;
            let canonical_args = json!({
                "target": "orchestration.db",
                "humanConfirmed": req.params.get("humanConfirmed").and_then(Value::as_bool).unwrap_or(false)
            });
            require_approval_for_action(
                store,
                principal,
                "backup.trigger",
                "orchestration.db",
                &canonical_args,
                false,
                now,
                approval_id,
            )?;
            let backups_dir = dir.join("backups");
            let backup_error = || {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.backupFailed",
                )
            };
            recheck_before_effect(store, principal, grant, approval_id, now)?;
            std::fs::create_dir_all(&backups_dir).map_err(|_| backup_error())?;
            let meta = std::fs::symlink_metadata(&backups_dir).map_err(|_| backup_error())?;
            if !meta.is_dir() {
                return Err(backup_error());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
                    return Err(backup_error());
                }
            }
            // A transaction/receipt failure must not permit the same approval
            // (or confirmed desktop request) to create a second backup.
            let identity = json!([
                store.generation(),
                principal.channel,
                principal.subject,
                approval_id.map_or_else(
                    || json!(["request", req.request_id]),
                    |id| json!(["approval", id])
                )
            ]);
            let backup_id = format!(
                "orchestration-{}",
                hex::encode(Sha256::digest(identity.to_string().as_bytes()))
            );
            let dest = backups_dir.join(format!("{backup_id}.db"));
            let unknown = || {
                OrchestrationError::new(
                    ErrorCode::EffectUnknown,
                    false,
                    "orch.error.backupReceiptUnavailable",
                )
            };
            match std::fs::symlink_metadata(&dest) {
                Ok(_) => return Err(unknown()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(backup_error()),
            }
            recheck_before_effect(store, principal, grant, approval_id, now)?;
            let (bytes, sha256) = store.backup_to_path_with_digest(&dest).map_err(|_| {
                if std::fs::symlink_metadata(&dest).is_ok() {
                    unknown()
                } else {
                    backup_error()
                }
            })?;
            let mut result = json!({
                "action": "backup.trigger",
                "backupId": backup_id,
                "bytes": bytes,
                "sha256": sha256
            });
            if is_desktop_human(principal) {
                result["backupPath"] = json!(dest.to_string_lossy());
            }
            Ok(result)
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.backupFailed",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_inventory_distinguishes_missing_from_unsafe_storage() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(backup_status(root).unwrap()["backupCount"], 0);
        std::fs::write(root.join("backups"), "not a directory").unwrap();
        assert_eq!(
            backup_status(root).unwrap_err().code,
            ErrorCode::RuntimeUnavailable
        );
        std::fs::remove_file(root.join("backups")).unwrap();
        std::fs::create_dir(root.join("backups")).unwrap();
        std::fs::write(root.join("backups/item.db"), "file presence only").unwrap();
        std::fs::write(root.join("orchestration.db"), "data").unwrap();
        let status = backup_status(root).unwrap();
        assert_eq!(status["backupCount"], 1);
        assert_eq!(status["dbBytes"], 4);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("backups/item.db"), root.join("backups/alias.db"))
                .unwrap();
            assert_eq!(
                backup_status(root).unwrap_err().code,
                ErrorCode::RuntimeUnavailable
            );
        }
    }
}
