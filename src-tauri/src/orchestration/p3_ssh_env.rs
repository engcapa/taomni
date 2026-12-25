//! P3 TASK-24a: SSH Remote Execution Environment (AC-16 / V-16 / §14.4).
//!
//! Security & recovery invariants:
//! - Independent toggle `ssh_env_enabled` (default OFF).
//! - Pinned host key fingerprint (`sha256:...`); ANY mismatch commits `frozen = 1` + `p3.ssh.frozen`
//!   immediately and blocks all further execution until explicitly re-pinned by Desktop Human.
//! - Dedicated restricted remote account (never `root`/`administrator`/`*`) & absolute worktree root.
//! - Dedicated remote execution lease bound to `(env_id, run_id, task_id, dispatch_id, lease_epoch)`.
//! - Disconnect marks `liveness = 'unverifiable'` and blocks task auto-retry / migration inside
//!   Core scheduler (`dispatch.rs`) until `reconcile_ssh_execution` verifies remote stop proof.
//! - Vault lock immediately freezes all running remote executions as `unverifiable`.

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::p3_settings::require_desktop_human;
use super::p3_ssh_transport::SshEnvRecord;
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

pub const DEFAULT_SSH_LEASE_TTL_MS: i64 = 15 * 60 * 1000;
pub const MAX_SSH_LEASE_TTL_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshEnvironmentRegistration {
    pub env_id: String,
    pub host: String,
    pub port: u16,
    pub restricted_account: String,
    pub host_fingerprint: String,
    pub worktree_root: String,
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
        let wt_path = Path::new(reg.worktree_root.trim());
        if !wt_path.is_absolute() || reg.worktree_root.contains("..") {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.sshWorktreeRootInvalid",
            ));
        }

        self.conn
            .execute(
                "INSERT INTO p3_ssh_environments
                 (env_id, host, port, restricted_account, host_fingerprint, worktree_root, frozen, freeze_reason, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL, ?7, ?7)
                 ON CONFLICT(env_id) DO UPDATE SET
                   host = excluded.host,
                   port = excluded.port,
                   restricted_account = excluded.restricted_account,
                   host_fingerprint = excluded.host_fingerprint,
                   worktree_root = excluded.worktree_root,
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
                    now
                ],
            )
            .map_err(|e| store_err("upsert p3 ssh env", e))?;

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
                "frozen": false
            }),
            seq,
        ))
    }

    pub fn load_ssh_environment(&self, env_id: &str) -> Result<SshEnvRecord, OrchestrationError> {
        let row: Option<(String, String, i64, String, String, String, i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT env_id, host, port, restricted_account, host_fingerprint, worktree_root, frozen, freeze_reason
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
            frozen: frozen != 0,
            freeze_reason,
        })
    }

    pub fn list_ssh_environments(&self) -> Result<Value, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT env_id, host, port, restricted_account, host_fingerprint, worktree_root, frozen, freeze_reason, updated_at_ms
                 FROM p3_ssh_environments ORDER BY updated_at_ms DESC",
            )
            .map_err(|e| store_err("list ssh envs", e))?;
        let rows: Vec<Value> = stmt
            .query_map([], |r| {
                Ok(json!({
                    "envId": r.get::<_, String>(0)?,
                    "host": r.get::<_, String>(1)?,
                    "port": r.get::<_, i64>(2)?,
                    "restrictedAccount": r.get::<_, String>(3)?,
                    "hostFingerprint": r.get::<_, String>(4)?,
                    "worktreeRoot": r.get::<_, String>(5)?,
                    "frozen": r.get::<_, i64>(6)? != 0,
                    "freezeReason": r.get::<_, Option<String>>(7)?,
                    "updatedAtMs": r.get::<_, i64>(8)?
                }))
            })
            .map_err(|e| store_err("map ssh envs", e))?
            .filter_map(Result::ok)
            .collect();
        Ok(json!({ "environments": rows }))
    }

    /// R4-06: Validate preconditions BEFORE touching live SSH transport:
    /// - switch ON, env not frozen
    /// - `(run_id, task_id, dispatch_id)` is an active, unfenced dispatch in SQLite -> returns authoritative DB `epoch`
    /// - any expired running SSH lease for `task_id` is transitioned to `unverifiable` and blocks re-dispatch!
    pub fn prepare_ssh_execution_start(
        &mut self,
        principal: &AuthenticatedPrincipal,
        env_id: &str,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        now: i64,
    ) -> Result<(SshEnvRecord, i64), OrchestrationError> {
        if !matches!(
            principal.role,
            PrincipalRole::Human | PrincipalRole::Coordinator
        ) {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.roleDenied",
            ));
        }
        if !self.load_p3_switches().ssh_env_enabled {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.p3SshDisabled",
            ));
        }
        let env = self.load_ssh_environment(env_id)?;
        if env.frozen {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.sshEnvironmentFrozen",
            )
            .with_details(json!({ "envId": env_id, "reason": env.freeze_reason })));
        }
        // Expire any overdue running remote execution so expired leases ALWAYS block re-dispatch!
        let _ = self.conn.execute(
            "UPDATE p3_ssh_executions SET state = 'lease_expired', liveness = 'unverifiable', updated_at_ms = ?2
             WHERE task_id = ?1 AND state = 'running' AND expires_at_ms <= ?2",
            params![task_id, now],
        );
        let blocked: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM p3_ssh_executions WHERE task_id = ?1 AND (liveness = 'unverifiable' OR (state = 'running' AND expires_at_ms <= ?2)))",
                params![task_id, now],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if blocked {
            return Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.sshTaskUnverifiableBlocked",
            ));
        }
        // Bind strictly to an active, unfenced dispatch in SQLite and derive authoritative epoch from DB!
        let db_epoch: Option<i64> = self
            .conn
            .query_row(
                "SELECT d.epoch FROM dispatches d
                 JOIN tasks t ON t.id = d.task_id AND t.active_dispatch_id = d.id
                 JOIN runs r ON r.id = t.run_id
                 WHERE d.id = ?1 AND t.id = ?2 AND t.run_id = ?3
                   AND d.state = 'active' AND d.fenced_at IS NULL AND r.state = 'active'",
                params![dispatch_id, task_id, run_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("verify active dispatch for ssh", e))?;
        let Some(authoritative_epoch) = db_epoch else {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.sshActiveDispatchRequired",
            ));
        };
        Ok((env, authoritative_epoch))
    }

    /// Record a remote SSH execution ONLY after trusted SSH transport verified host key & started remote process.
    #[allow(clippy::too_many_arguments)]
    pub fn record_started_ssh_execution(
        &mut self,
        remote_execution_id: &str,
        remote_command_id: &str,
        env_id: &str,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        lease_epoch: i64,
        expires_at_ms: i64,
        now: i64,
    ) -> Result<(SshExecutionRecord, u64), OrchestrationError> {
        self.conn
            .execute(
                "INSERT INTO p3_ssh_executions
                 (remote_execution_id, env_id, run_id, task_id, dispatch_id, lease_epoch, state, liveness,
                  exit_code, stop_proof_json, expires_at_ms, created_at_ms, updated_at_ms, remote_command_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', 'live', NULL, NULL, ?7, ?8, ?8, ?9)",
                params![
                    remote_execution_id,
                    env_id,
                    run_id,
                    task_id,
                    dispatch_id,
                    lease_epoch,
                    expires_at_ms,
                    now,
                    remote_command_id
                ],
            )
            .map_err(|e| store_err("insert ssh execution", e))?;
        let seq = self
            .append_event(
                Some(run_id),
                remote_execution_id,
                1,
                "p3.ssh.execution_started",
                &json!({
                    "remoteExecutionId": remote_execution_id,
                    "remoteCommandId": remote_command_id,
                    "envId": env_id,
                    "taskId": task_id,
                    "dispatchId": dispatch_id,
                    "leaseEpoch": lease_epoch,
                    "expiresAtMs": expires_at_ms
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((
            SshExecutionRecord {
                remote_execution_id: remote_execution_id.to_string(),
                env_id: env_id.into(),
                run_id: run_id.into(),
                task_id: task_id.into(),
                dispatch_id: dispatch_id.into(),
                lease_epoch,
                state: "running".into(),
                liveness: "live".into(),
                expires_at_ms,
            },
            seq,
        ))
    }

    pub fn lookup_ssh_execution_for_transport(
        &self,
        remote_execution_id: &str,
    ) -> Result<(SshEnvRecord, String, String, String, String, i64), OrchestrationError> {
        let row: Option<(String, String, String, String, Option<String>, i64)> = self
            .conn
            .query_row(
                "SELECT env_id, run_id, task_id, state, remote_command_id, expires_at_ms
                 FROM p3_ssh_executions WHERE remote_execution_id = ?1",
                [remote_execution_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("lookup ssh exec", e))?;
        let Some((env_id, run_id, task_id, state, remote_cmd_id, expires_at_ms)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.sshExecutionNotFound",
            ));
        };
        let env = self.load_ssh_environment(&env_id)?;
        Ok((
            env,
            run_id,
            task_id,
            state,
            remote_cmd_id.unwrap_or_default(),
            expires_at_ms,
        ))
    }

    pub fn commit_ssh_lease_renewal(
        &mut self,
        remote_execution_id: &str,
        new_expires_at_ms: i64,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        let updated = self
            .conn
            .execute(
                "UPDATE p3_ssh_executions SET expires_at_ms = ?2, updated_at_ms = ?3
                 WHERE remote_execution_id = ?1 AND state = 'running' AND liveness = 'live'",
                params![remote_execution_id, new_expires_at_ms, now],
            )
            .map_err(|e| store_err("commit ssh lease renewal", e))?;
        if updated != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.sshExecutionNotLive",
            ));
        }
        let seq = self
            .append_event(
                None,
                remote_execution_id,
                2,
                "p3.ssh.lease_renewed",
                &json!({ "remoteExecutionId": remote_execution_id, "expiresAtMs": new_expires_at_ms }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((
            json!({
                "remoteExecutionId": remote_execution_id,
                "renewed": true,
                "expiresAtMs": new_expires_at_ms
            }),
            seq,
        ))
    }

    /// Permanently freeze an SSH environment and mark any active executions on it `unverifiable`.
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
             WHERE env_id = ?1 AND state = 'running'",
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

    /// Record SSH disconnect: mark remote execution `unverifiable` so Core blocks migration & auto-retry.
    pub fn mark_ssh_execution_disconnected(
        &mut self,
        remote_execution_id: &str,
        reason: &str,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT run_id, task_id, dispatch_id FROM p3_ssh_executions WHERE remote_execution_id = ?1",
                [remote_execution_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup ssh exec", e))?;
        let Some((run_id, task_id, dispatch_id)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.sshExecutionNotFound",
            ));
        };
        self.conn
            .execute(
                "UPDATE p3_ssh_executions SET state = 'disconnected', liveness = 'unverifiable', updated_at_ms = ?2
                 WHERE remote_execution_id = ?1",
                params![remote_execution_id, now],
            )
            .map_err(|e| store_err("mark ssh disconnected", e))?;
        let _ = self.abandon_dispatch(&dispatch_id, now);
        let seq = self
            .append_event(
                Some(&run_id),
                remote_execution_id,
                2,
                "p3.ssh.disconnected_unverifiable",
                &json!({
                    "remoteExecutionId": remote_execution_id,
                    "taskId": task_id,
                    "dispatchId": dispatch_id,
                    "reason": reason,
                    "migrationBlocked": true,
                    "autoRetryBlocked": true
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((
            json!({
                "remoteExecutionId": remote_execution_id,
                "state": "disconnected",
                "liveness": "unverifiable",
                "migrationBlocked": true,
                "autoRetryBlocked": true
            }),
            seq,
        ))
    }

    /// Reconcile an unverifiable/disconnected remote SSH execution with an explicit remote stop proof.
    pub fn reconcile_ssh_execution_after_verify(
        &mut self,
        principal: &AuthenticatedPrincipal,
        remote_execution_id: &str,
        proof: &SshStopProof,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        require_desktop_human(principal)?;
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT run_id, task_id, env_id FROM p3_ssh_executions WHERE remote_execution_id = ?1",
                [remote_execution_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup ssh exec reconcile", e))?;
        let Some((run_id, task_id, env_id)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.sshExecutionNotFound",
            ));
        };
        let proof_json = serde_json::to_string(proof).unwrap_or_else(|_| "{}".into());
        let (next_state, next_liveness) = if proof.verified_stopped {
            ("stopped", "exited_reclaimed")
        } else {
            ("disconnected", "unverifiable")
        };
        self.conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = ?2, liveness = ?3, exit_code = ?4, stop_proof_json = ?5, updated_at_ms = ?6
                 WHERE remote_execution_id = ?1",
                params![
                    remote_execution_id,
                    next_state,
                    next_liveness,
                    proof.exit_code.map(i64::from),
                    proof_json,
                    now
                ],
            )
            .map_err(|e| store_err("update ssh reconcile", e))?;
        let seq = self
            .append_event(
                Some(&run_id),
                remote_execution_id,
                3,
                "p3.ssh.reconciled",
                &json!({
                    "remoteExecutionId": remote_execution_id,
                    "envId": env_id,
                    "taskId": task_id,
                    "verifiedStopped": proof.verified_stopped,
                    "liveness": next_liveness,
                    "exitCode": proof.exit_code,
                    "reconciledBy": principal.subject
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((
            json!({
                "remoteExecutionId": remote_execution_id,
                "state": next_state,
                "liveness": next_liveness,
                "verifiedStopped": proof.verified_stopped,
                "migrationUnblocked": proof.verified_stopped
            }),
            seq,
        ))
    }

    /// Freeze all running remote SSH executions on Vault lock (TASK-24a / R3-06).
    pub fn freeze_running_ssh_executions_on_vault_lock(&mut self, now: i64) -> usize {
        self.conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = 'vault_locked_frozen', liveness = 'unverifiable', updated_at_ms = ?1
                 WHERE state = 'running'",
                [now],
            )
            .unwrap_or(0)
    }
}
