//! SSH remote execution persistence & recovery lifecycle split from `p3_ssh_env.rs` (R4-06, R5-04).

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::effects::{EffectIntent, EffectState};
use super::p3_settings::require_desktop_human;
use super::p3_ssh_env::{SshExecutionRecord, SshStopProof};
use super::p3_ssh_transport::SshEnvRecord;
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use uuid::Uuid;

impl OrchestrationStore {
    /// R4-06 & R5-04: Validate preconditions and atomically pre-persist `remote_execution_id`
    /// (`state = 'starting'`, `liveness = 'unverifiable'`) + `effects` row BEFORE touching live SSH:
    /// - switch ON, env not frozen
    /// - expires overdue running leases to `unverifiable`
    /// - blocks ANY active (`starting`/`running`) OR `unverifiable` execution on `task_id`
    /// - binds strictly to active unfenced dispatch in SQLite and derives authoritative epoch
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_ssh_execution_start(
        &mut self,
        principal: &AuthenticatedPrincipal,
        env_id: &str,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        expires_at_ms: i64,
        now: i64,
    ) -> Result<(SshEnvRecord, i64, String), OrchestrationError> {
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
        let _ = self.conn.execute(
            "UPDATE p3_ssh_executions SET state = 'lease_expired', liveness = 'unverifiable', updated_at_ms = ?2
             WHERE task_id = ?1 AND state = 'running' AND expires_at_ms <= ?2",
            params![task_id, now],
        );
        let existing: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT remote_execution_id, state, liveness
                 FROM p3_ssh_executions
                 WHERE task_id = ?1 AND liveness != 'exited_reclaimed'
                 ORDER BY updated_at_ms DESC LIMIT 1",
                [task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("check existing ssh execution", e))?;
        if let Some((existing_id, existing_state, existing_liveness)) = existing {
            if existing_state == "running" || existing_state == "starting" {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshExecutionAlreadyActive",
                )
                .with_details(json!({
                    "remoteExecutionId": existing_id,
                    "state": existing_state,
                    "liveness": existing_liveness
                })));
            }
            return Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.sshTaskUnverifiableBlocked",
            )
            .with_details(json!({
                "remoteExecutionId": existing_id,
                "state": existing_state,
                "liveness": existing_liveness
            })));
        }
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

        let remote_execution_id = format!("sshx-{}", Uuid::new_v4().simple());
        self.conn
            .execute(
                "INSERT INTO p3_ssh_executions
                 (remote_execution_id, env_id, run_id, task_id, dispatch_id, lease_epoch, state, liveness,
                  exit_code, stop_proof_json, expires_at_ms, created_at_ms, updated_at_ms, remote_command_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'starting', 'unverifiable', NULL, NULL, ?7, ?8, ?8, '')",
                params![
                    remote_execution_id,
                    env_id,
                    run_id,
                    task_id,
                    dispatch_id,
                    authoritative_epoch,
                    expires_at_ms,
                    now
                ],
            )
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshExecutionAlreadyActive",
                )
            })?;
        self.prepare_effect(
            &principal.subject,
            "ssh.exec_start",
            &EffectIntent {
                operation_id: remote_execution_id.clone(),
                run_id: run_id.to_string(),
                task_id: task_id.to_string(),
                dispatch_id: dispatch_id.to_string(),
                request_id: remote_execution_id.clone(),
                kind: "ssh.exec_start".into(),
                target_ref: format!("{env_id}:{task_id}"),
            },
            now,
        )?;
        self.mark_effect_dispatched(&remote_execution_id, now)?;
        Ok((env, authoritative_epoch, remote_execution_id))
    }

    /// Transition a pre-persisted `starting` SSH execution to `running`/`live` after trusted SSH proof.
    #[allow(clippy::too_many_arguments)]
    pub fn confirm_started_ssh_execution(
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
        let updated = self
            .conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = 'running', liveness = 'live', remote_command_id = ?2,
                     expires_at_ms = ?3, updated_at_ms = ?4
                 WHERE remote_execution_id = ?1 AND state = 'starting'",
                params![remote_execution_id, remote_command_id, expires_at_ms, now],
            )
            .map_err(|e| store_err("confirm started ssh execution", e))?;
        if updated != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.sshExecutionNotStarting",
            ));
        }
        let _ = self.settle_effect(
            remote_execution_id,
            EffectState::Confirmed,
            Some(remote_command_id),
            None,
            None,
            now,
        );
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

    /// Mark a pre-persisted `starting` SSH execution confirmed-not-sent (failed strictly before `channel.exec`).
    pub fn mark_ssh_start_not_sent(
        &mut self,
        remote_execution_id: &str,
        terminal_state: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = ?2, liveness = 'exited_reclaimed', updated_at_ms = ?3
                 WHERE remote_execution_id = ?1 AND state = 'starting'",
                params![remote_execution_id, terminal_state, now],
            )
            .map_err(|e| store_err("mark ssh start not sent", e))?;
        let _ = self.settle_effect(
            remote_execution_id,
            EffectState::Failed,
            None,
            Some(terminal_state),
            None,
            now,
        );
        Ok(())
    }

    /// Retain a pre-persisted `starting` SSH execution as `start_unknown`/`unverifiable` on lost
    /// response or mid-start disconnect so blind retries are strictly forbidden until stop reconciliation!
    pub fn mark_ssh_start_unknown(
        &mut self,
        remote_execution_id: &str,
        run_id: &str,
        task_id: &str,
        reason: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = 'start_unknown', liveness = 'unverifiable', updated_at_ms = ?2
                 WHERE remote_execution_id = ?1 AND state = 'starting'",
                params![remote_execution_id, now],
            )
            .map_err(|e| store_err("mark ssh start unknown", e))?;
        let _ = self.conn.execute(
            "UPDATE effects SET state = 'unknown', updated_at = ?2 WHERE operation_id = ?1",
            params![remote_execution_id, now],
        );
        let _ = self.append_event(
            Some(run_id),
            remote_execution_id,
            2,
            "p3.ssh.start_unknown",
            &json!({
                "remoteExecutionId": remote_execution_id,
                "taskId": task_id,
                "reason": reason,
                "liveness": "unverifiable"
            }),
            now,
        );
        Ok(())
    }

    /// R5-04: On process restart, no surviving SSH channel or remote liveness can be assumed;
    /// transition every orphaned `starting`/`running` row to `unverifiable` before serving.
    pub fn recover_orphaned_ssh_executions_on_startup(
        &mut self,
        now: i64,
    ) -> Result<usize, OrchestrationError> {
        let affected = self
            .conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = CASE WHEN state = 'starting' THEN 'start_unknown' ELSE 'disconnected' END,
                     liveness = 'unverifiable',
                     updated_at_ms = ?1
                 WHERE state IN ('starting', 'running') AND liveness != 'exited_reclaimed'",
                [now],
            )
            .map_err(|e| store_err("recover orphaned ssh executions", e))?;
        if affected > 0 {
            let _ = self.conn.execute(
                "UPDATE effects SET state = 'unknown', updated_at = ?1
                 WHERE kind = 'ssh.exec_start'
                   AND operation_id IN (SELECT remote_execution_id FROM p3_ssh_executions WHERE liveness = 'unverifiable')",
                [now],
            );
        }
        Ok(affected)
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
        if proof.verified_stopped {
            let _ = self.conn.execute(
                "UPDATE effects SET state = 'compensated', updated_at = ?2
                 WHERE operation_id = ?1 AND state IN ('prepared', 'dispatched', 'unknown')",
                params![remote_execution_id, now],
            );
        }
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

    /// Freeze all starting/running remote SSH executions on Vault lock (TASK-24a / R3-06 / R5-04).
    pub fn freeze_running_ssh_executions_on_vault_lock(&mut self, now: i64) -> usize {
        self.conn
            .execute(
                "UPDATE p3_ssh_executions
                 SET state = 'vault_locked_frozen', liveness = 'unverifiable', updated_at_ms = ?1
                 WHERE state IN ('starting', 'running')",
                [now],
            )
            .unwrap_or(0)
    }
}
