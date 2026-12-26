//! P3 TASK-24a: SSH Remote Execution Environment registry & freeze controls (AC-16 / V-16 / §14.4).
//! Execution pre-persistence, disconnect, restart recovery, and reconciliation live in `p3_ssh_exec_store.rs`.

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::p3_settings::require_desktop_human;
use super::p3_ssh_transport::SshEnvRecord;
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const DEFAULT_SSH_LEASE_TTL_MS: i64 = 15 * 60 * 1000;
pub const MAX_SSH_LEASE_TTL_MS: i64 = 60 * 60 * 1000;
pub const DEFAULT_REMOTE_EXECUTOR_PATH: &str = "taomni-remote-exec";
pub const REMOTE_EXECUTOR_CONTRACT_V1: &str = "taomni-remote-exec.v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshEnvironmentRegistration {
    pub env_id: String,
    pub host: String,
    pub port: u16,
    pub restricted_account: String,
    pub host_fingerprint: String,
    pub worktree_root: String,
    #[serde(default)]
    pub credential_vault_ref: Option<String>,
    #[serde(default)]
    pub remote_executor_path: Option<String>,
    #[serde(default)]
    pub remote_executor_contract: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshExecutionRecord {
    pub remote_execution_id: String,
    pub env_id: String,
    pub run_id: String,
    pub task_id: String,
    pub dispatch_id: String,
    pub lease_epoch: i64,
    pub state: String,
    pub liveness: String,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshStopProof {
    pub verified_stopped: bool,
    pub exit_code: Option<i32>,
    pub checked_at_ms: i64,
    pub host_fingerprint: String,
    #[serde(default)]
    pub evidence: Option<String>,
}

fn validate_restricted_account(account: &str) -> Result<(), OrchestrationError> {
    let trimmed = account.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || matches!(lower.as_str(), "root" | "administrator" | "system" | "*")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.sshRestrictedAccountInvalid",
        ));
    }
    Ok(())
}

pub(crate) fn is_valid_remote_absolute_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed
            .bytes()
            .any(|b| b < 0x20 || matches!(b, b';' | b'|' | b'&' | b'$' | b'`' | b'\'' | b'"'))
    {
        return false;
    }
    let is_posix_abs = trimmed.starts_with('/');
    let bytes = trimmed.as_bytes();
    let is_win_abs = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    is_posix_abs || is_win_abs
}

fn validate_fingerprint(fp: &str) -> Result<(), OrchestrationError> {
    let trimmed = fp.trim();
    if !trimmed.starts_with("SHA256:") && !trimmed.starts_with("sha256:") || trimmed.len() < 16 {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.sshFingerprintInvalid",
        ));
    }
    Ok(())
}

fn validate_credential_vault_ref(raw: Option<&str>) -> Result<String, OrchestrationError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(String::new());
    };
    if val.contains("-----BEGIN")
        || val.contains("PRIVATE KEY")
        || val.contains('\n')
        || val.contains('\r')
        || !val.starts_with(crate::vault::VAULT_REF_PREFIX)
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.sshCredentialMustUseVaultRef",
        ));
    }
    let id = val
        .strip_prefix(crate::vault::VAULT_REF_PREFIX)
        .unwrap_or("")
        .trim();
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.sshCredentialMustUseVaultRef",
        ));
    }
    Ok(format!("{}{id}", crate::vault::VAULT_REF_PREFIX))
}

fn validate_remote_executor_path(raw: Option<&str>) -> Result<String, OrchestrationError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(DEFAULT_REMOTE_EXECUTOR_PATH.to_string());
    };
    if val.len() > 256
        || val.contains("..")
        || !val.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'/' | b'\\' | b'.' | b'_' | b'-' | b':')
        })
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.sshRemoteExecutorInvalid",
        ));
    }
    Ok(val.to_string())
}

fn validate_remote_executor_contract(raw: Option<&str>) -> Result<String, OrchestrationError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(REMOTE_EXECUTOR_CONTRACT_V1.to_string());
    };
    if val != REMOTE_EXECUTOR_CONTRACT_V1 {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.sshRemoteExecutorContractUnsupported",
        ));
    }
    Ok(val.to_string())
}

impl OrchestrationStore {
    /// Register or re-pin an SSH remote execution environment (Desktop Human only, switch must be ON).
    pub fn register_ssh_environment(
        &mut self,
        principal: &AuthenticatedPrincipal,
        reg: &SshEnvironmentRegistration,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        require_desktop_human(principal)?;
        if !self.load_p3_switches().ssh_env_enabled {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.p3SshDisabled",
            ));
        }
        if reg.env_id.trim().is_empty() || reg.host.trim().is_empty() || reg.port == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidSshEnvironment",
            ));
        }
        validate_restricted_account(&reg.restricted_account)?;
        validate_fingerprint(&reg.host_fingerprint)?;
        if !is_valid_remote_absolute_path(&reg.worktree_root) {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.sshWorktreeRootInvalid",
            ));
        }
        let vault_ref = validate_credential_vault_ref(reg.credential_vault_ref.as_deref())?;
        let executor_path = validate_remote_executor_path(reg.remote_executor_path.as_deref())?;
        let executor_contract =
            validate_remote_executor_contract(reg.remote_executor_contract.as_deref())?;

        let pinned: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM p3_ssh_executions WHERE env_id=?1 AND liveness!='exited_reclaimed')",
            [reg.env_id.trim()], |r| r.get(0),
        ).map_err(|e| store_err("check pinned SSH environment",e))?;
        if pinned {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.sshExecutionAlreadyActive",
            ));
        }
        self.conn
            .execute(
                "INSERT INTO p3_ssh_environments
                 (env_id, host, port, restricted_account, host_fingerprint, worktree_root,
                  credential_vault_ref, remote_executor_path, remote_executor_contract,
                  frozen, freeze_reason, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, NULL, ?10, ?10)
                 ON CONFLICT(env_id) DO UPDATE SET
                   host = excluded.host,
                   port = excluded.port,
                   restricted_account = excluded.restricted_account,
                   host_fingerprint = excluded.host_fingerprint,
                   worktree_root = excluded.worktree_root,
                   credential_vault_ref = excluded.credential_vault_ref,
                   remote_executor_path = excluded.remote_executor_path,
                   remote_executor_contract = excluded.remote_executor_contract,
                   frozen = 0,
                   freeze_reason = NULL,
                   updated_at_ms = excluded.updated_at_ms",
                params![
                    reg.env_id.trim(),
                    reg.host.trim(),
                    reg.port as i64,
                    reg.restricted_account.trim(),
                    reg.host_fingerprint.trim(),
                    reg.worktree_root.trim(),
                    vault_ref,
                    executor_path,
                    executor_contract,
                    now
                ],
            )
            .map_err(|e| store_err("upsert p3 ssh env", e))?;

        let vault_ref_opt = (!vault_ref.is_empty()).then_some(vault_ref);
        let seq = self
            .append_event(
                None,
                reg.env_id.trim(),
                1,
                "p3.ssh.env_registered",
                &json!({
                    "envId": reg.env_id.trim(),
                    "host": reg.host.trim(),
                    "port": reg.port,
                    "restrictedAccount": reg.restricted_account.trim(),
                    "hostFingerprint": reg.host_fingerprint.trim(),
                    "worktreeRoot": reg.worktree_root.trim(),
                    "credentialVaultRef": vault_ref_opt,
                    "remoteExecutorPath": executor_path,
                    "remoteExecutorContract": executor_contract,
                    "actor": principal.subject
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;

        Ok((
            json!({
                "envId": reg.env_id.trim(),
                "host": reg.host.trim(),
                "port": reg.port,
                "restrictedAccount": reg.restricted_account.trim(),
                "hostFingerprint": reg.host_fingerprint.trim(),
                "credentialVaultRef": vault_ref_opt,
                "remoteExecutorPath": executor_path,
                "remoteExecutorContract": executor_contract,
                "frozen": false
            }),
            seq,
        ))
    }

    pub fn load_ssh_environment(&self, env_id: &str) -> Result<SshEnvRecord, OrchestrationError> {
        type SshEnvRow = (
            String,
            String,
            i64,
            String,
            String,
            String,
            String,
            String,
            String,
            i64,
            Option<String>,
        );
        let row: Option<SshEnvRow> = self
            .conn
            .query_row(
                "SELECT env_id, host, port, restricted_account, host_fingerprint, worktree_root,
                        credential_vault_ref, remote_executor_path, remote_executor_contract,
                        frozen, freeze_reason
                 FROM p3_ssh_environments WHERE env_id = ?1",
                [env_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                        r.get(10)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("load ssh env", e))?;
        let Some((
            env_id,
            host,
            port,
            restricted_account,
            host_fingerprint,
            worktree_root,
            credential_vault_ref,
            remote_executor_path,
            remote_executor_contract,
            frozen,
            freeze_reason,
        )) = row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.sshEnvNotFound",
            ));
        };
        Ok(SshEnvRecord {
            env_id,
            host,
            port: port as u16,
            restricted_account,
            host_fingerprint,
            worktree_root,
            credential_vault_ref: (!credential_vault_ref.trim().is_empty())
                .then_some(credential_vault_ref),
            remote_executor_path: if remote_executor_path.trim().is_empty() {
                DEFAULT_REMOTE_EXECUTOR_PATH.to_string()
            } else {
                remote_executor_path
            },
            remote_executor_contract: if remote_executor_contract.trim().is_empty() {
                REMOTE_EXECUTOR_CONTRACT_V1.to_string()
            } else {
                remote_executor_contract
            },
            frozen: frozen != 0,
            freeze_reason,
        })
    }

    pub fn list_ssh_environments(&self) -> Result<Value, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT env_id, host, port, restricted_account, host_fingerprint, worktree_root,
                        credential_vault_ref, remote_executor_path, remote_executor_contract,
                        frozen, freeze_reason, updated_at_ms
                 FROM p3_ssh_environments ORDER BY updated_at_ms DESC",
            )
            .map_err(|e| store_err("list ssh envs", e))?;
        let rows: Vec<Value> = stmt
            .query_map([], |r| {
                let vault_ref: String = r.get(6)?;
                let vault_ref_opt = (!vault_ref.trim().is_empty()).then_some(vault_ref);
                Ok(json!({
                    "envId": r.get::<_, String>(0)?,
                    "host": r.get::<_, String>(1)?,
                    "port": r.get::<_, i64>(2)?,
                    "restrictedAccount": r.get::<_, String>(3)?,
                    "hostFingerprint": r.get::<_, String>(4)?,
                    "worktreeRoot": r.get::<_, String>(5)?,
                    "credentialVaultRef": vault_ref_opt,
                    "remoteExecutorPath": r.get::<_, String>(7)?,
                    "remoteExecutorContract": r.get::<_, String>(8)?,
                    "frozen": r.get::<_, i64>(9)? != 0,
                    "freezeReason": r.get::<_, Option<String>>(10)?,
                    "updatedAtMs": r.get::<_, i64>(11)?
                }))
            })
            .map_err(|e| store_err("map ssh envs", e))?
            .filter_map(Result::ok)
            .collect();
        Ok(json!({ "environments": rows }))
    }

    /// Permanently freeze an SSH environment and mark any active/starting executions on it `unverifiable`.
    pub fn freeze_ssh_environment(
        &mut self,
        env_id: &str,
        reason: &str,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        self.conn
            .execute(
                "UPDATE p3_ssh_environments SET frozen = 1, freeze_reason = ?2, updated_at_ms = ?3 WHERE env_id = ?1",
                params![env_id, reason, now],
            )
            .map_err(|e| store_err("freeze ssh env", e))?;
        let _ = self.conn.execute(
            "UPDATE p3_ssh_executions SET state = 'frozen', liveness = 'unverifiable', updated_at_ms = ?2
             WHERE env_id = ?1 AND state IN ('starting', 'running')",
            params![env_id, now],
        );
        self.append_event(
            None,
            env_id,
            1,
            "p3.ssh.frozen",
            &json!({ "envId": env_id, "reason": reason }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }
}
