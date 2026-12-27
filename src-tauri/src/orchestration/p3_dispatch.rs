//! P3 wire command dispatcher for SSH Remote Environments (TASK-24a / R4-06), Bots/IM (TASK-24b),
//! and External MCP Grants (TASK-24c).
//!
//! R4-06 invariants:
//! - ALL SSH mutating commands pass through standard idempotency check/commit (no special bypass!).
//! - Host identity, remote start confirmation, lease renewal, and stop proof MUST come from
//!   `OrchestrationService::ssh_transport()` (real `russh` handshake + remote exec), NEVER from
//!   caller-supplied `presentedHostFingerprint`, `leaseEpoch`, or `verifiedStopped`!

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::dispatch_cmd::{parse_params, req_str};
use super::p3_external_mcp::ExternalMcpGrantInput;
use super::p3_im_bridge::{ImInboundMessage, ImPolicyInput};
use super::p3_ssh_env::{
    DEFAULT_SSH_LEASE_TTL_MS, MAX_SSH_LEASE_TTL_MS, SshEnvironmentRegistration, SshStopProof,
};
use super::p3_ssh_transport::{SshLeaseOutcome, SshProbeOutcome, SshStartOutcome};
use super::scheduler::{IdempotencyCheck, store_err};
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use rusqlite::params;
use serde_json::{Value, json};

fn clear_in_flight_idempotency(
    service: &OrchestrationService,
    principal_key: &str,
    command: &str,
    request_id: &str,
) {
    let _ = service.commit(|s| {
        s.conn
            .execute(
                "DELETE FROM idempotency_keys
                 WHERE generation = ?1 AND principal_id = ?2 AND command = ?3 AND request_id = ?4 AND state = 'in_flight'",
                params![s.generation(), principal_key, command, request_id],
            )
            .map_err(|e| store_err("clear in-flight idempotency", e))?;
        Ok(())
    });
}

/// Service-level entry for `ssh.exec_start`, `ssh.exec_renew`, and `ssh.exec_reconcile`:
/// - Enforces vault lock, admission authorization, and standard `idempotency_keys` check/commit.
/// - Obtains host identity & execution/stop/renewal proof strictly from `service.ssh_transport()`.
/// - Permanently commits `frozen = 1` + `p3.ssh.frozen` on any transport host key mismatch!
pub(super) fn execute_ssh_verified_service(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    epoch: u64,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    if service.is_vault_locked() {
        return Err(OrchestrationError::new(
            ErrorCode::VaultLocked,
            true,
            "orch.error.vaultLocked",
        ));
    }
    let principal_key = format!("{}:{}", principal.channel, principal.subject);

    // Atomic admission + idempotency check BEFORE touching SSH transport!
    let cached_or_proceed = service.commit(|store| {
        super::command_authority::verify_live_mutation(service, &req.command, epoch)?;
        super::admission::authorize(store, principal, req)?;
        match store.idempotency_check(
            &principal_key,
            &req.command,
            &req.request_id,
            &req.params,
            now,
        )? {
            IdempotencyCheck::Cached(val) => {
                let seq = store.watermark_seq().unwrap_or(0);
                Ok(Some((seq, val)))
            }
            IdempotencyCheck::InFlight => Err(OrchestrationError::new(
                ErrorCode::Conflict,
                true,
                "orch.error.requestInFlight",
            )),
            IdempotencyCheck::Proceed => Ok(None),
        }
    })?;
    if let Some((seq, val)) = cached_or_proceed {
        return Ok((seq, val, Some("idempotent_replay")));
    }

    let outcome = execute_ssh_verified_inner(service, principal, req, &principal_key, now, epoch);
    if outcome.is_err() {
        clear_in_flight_idempotency(service, &principal_key, &req.command, &req.request_id);
    }
    outcome
}

fn execute_ssh_verified_inner(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    principal_key: &str,
    now: i64,
    epoch: u64,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    let transport = service.ssh_transport();
    match req.command.as_str() {
        "ssh.exec_start" => {
            let env_id = req_str(&req.params, "envId")?;
            let run_id = req_str(&req.params, "runId")?;
            let task_id = req_str(&req.params, "taskId")?;
            let dispatch_id = req_str(&req.params, "dispatchId")?;
            let ttl_ms = req
                .params
                .get("ttlMs")
                .and_then(Value::as_i64)
                .unwrap_or(DEFAULT_SSH_LEASE_TTL_MS)
                .clamp(5_000, MAX_SSH_LEASE_TTL_MS);
            let expires_at_ms = now + ttl_ms;

            // R5-04: Persist stable `remote_execution_id` (`state='starting'`, `liveness='unverifiable'`)
            // + `effects` row atomically BEFORE touching live SSH transport, blocking concurrent duplicate starts!
            let (env, authoritative_epoch, remote_execution_id) = service.commit(|s| {
                super::command_authority::verify_live_mutation(service, &req.command, epoch)?;
                s.prepare_ssh_execution_start(
                    principal,
                    &env_id,
                    &run_id,
                    &task_id,
                    &dispatch_id,
                    expires_at_ms,
                    now,
                )
            })?;

            match transport.start_execution(
                &env,
                &remote_execution_id,
                &run_id,
                &task_id,
                &dispatch_id,
                authoritative_epoch,
                expires_at_ms,
            ) {
                Ok(SshStartOutcome::NotSent(err)) => {
                    service.commit(|s| {
                        s.mark_ssh_start_not_sent(
                            &remote_execution_id,
                            "start_failed_not_sent",
                            now,
                        )
                    })?;
                    Err(err)
                }
                Ok(SshStartOutcome::HostFingerprintMismatch {
                    observed_fingerprint,
                }) => {
                    let _ = service.commit(|s| {
                        s.mark_ssh_start_not_sent(
                            &remote_execution_id,
                            "aborted_host_mismatch",
                            now,
                        )?;
                        s.freeze_ssh_environment(&env_id, "host_fingerprint_changed", now)
                            .map(|_| ())
                    });
                    Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.sshHostFingerprintChanged",
                    )
                    .with_details(json!({
                        "envId": env_id,
                        "observedFingerprint": observed_fingerprint,
                        "frozen": true
                    })))
                }
                Ok(SshStartOutcome::Started {
                    observed_fingerprint,
                    remote_command_id,
                }) => {
                    if observed_fingerprint != env.host_fingerprint {
                        let _ = service.commit(|s| {
                            s.mark_ssh_start_unknown(
                                &remote_execution_id,
                                &run_id,
                                &task_id,
                                "host_fingerprint_changed_post_start",
                                now,
                            )?;
                            s.freeze_ssh_environment(&env_id, "host_fingerprint_changed", now)
                                .map(|_| ())
                        });
                        return Err(OrchestrationError::new(
                            ErrorCode::Conflict,
                            false,
                            "orch.error.sshHostFingerprintChanged",
                        ));
                    }
                    service.commit(|s| {
                        let (rec, seq) = s.confirm_started_ssh_execution(
                            &remote_execution_id,
                            &remote_command_id,
                            &env_id,
                            &run_id,
                            &task_id,
                            &dispatch_id,
                            authoritative_epoch,
                            expires_at_ms,
                            now,
                        )?;
                        let mut val = serde_json::to_value(rec).unwrap_or(Value::Null);
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("remoteCommandId".into(), json!(remote_command_id));
                        }
                        s.idempotency_commit(
                            principal_key,
                            &req.command,
                            &req.request_id,
                            &remote_execution_id,
                            &val,
                        )?;
                        Ok((seq, val, None))
                    })
                }
                Err(err) => {
                    // Errors strictly BEFORE `channel.exec` (unconfigured, connect failed, auth rejected,
                    // vault locked) confirm the remote process never started.
                    // Any other failure (lost response, timeout, EOF, malformed JSON, channel.exec failure)
                    // MUST retain `p3_ssh_executions` as `start_unknown`/`unverifiable` to forbid blind retry!
                    let confirmed_not_sent = matches!(
                        err.code,
                        ErrorCode::ToolUnavailable
                            | ErrorCode::Unauthorized
                            | ErrorCode::VaultLocked
                            | ErrorCode::InvalidInput
                            | ErrorCode::NotFound
                    );
                    if confirmed_not_sent {
                        let _ = service.commit(|s| {
                            s.mark_ssh_start_not_sent(
                                &remote_execution_id,
                                "start_failed_not_sent",
                                now,
                            )
                        });
                        Err(err)
                    } else {
                        let _ = service.commit(|s| {
                            s.mark_ssh_start_unknown(
                                &remote_execution_id,
                                &run_id,
                                &task_id,
                                &err.message_key,
                                now,
                            )
                        });
                        Err(OrchestrationError::new(
                            ErrorCode::EffectUnknown,
                            false,
                            err.message_key,
                        )
                        .with_details(json!({
                            "remoteExecutionId": remote_execution_id,
                            "liveness": "unverifiable",
                            "reconcileRequired": true
                        })))
                    }
                }
            }
        }
        "ssh.exec_renew" => {
            let remote_execution_id = req_str(&req.params, "remoteExecutionId")?;
            let ttl_ms = req
                .params
                .get("ttlMs")
                .and_then(Value::as_i64)
                .unwrap_or(DEFAULT_SSH_LEASE_TTL_MS)
                .clamp(5_000, MAX_SSH_LEASE_TTL_MS);
            let (env, _run_id, _task_id, state, remote_cmd_id, cur_exp) = service.commit(|s| {
                super::command_authority::verify_live_mutation(service, &req.command, epoch)?;
                s.lookup_ssh_execution_for_transport(&remote_execution_id)
            })?;
            if env.frozen {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshEnvironmentFrozen",
                ));
            }
            if state != "running" || cur_exp <= now {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshExecutionNotLive",
                ));
            }
            let new_exp = now + ttl_ms;
            match transport.renew_lease(&env, &remote_execution_id, &remote_cmd_id, new_exp)? {
                SshLeaseOutcome::HostFingerprintMismatch { .. } => {
                    let _ = service.commit(|s| {
                        s.freeze_ssh_environment(
                            &env.env_id,
                            "host_fingerprint_changed_on_renew",
                            now,
                        )
                    });
                    Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.sshHostFingerprintChanged",
                    ))
                }
                SshLeaseOutcome::Renewed {
                    observed_fingerprint,
                    expires_at_ms,
                    ..
                } => {
                    if observed_fingerprint != env.host_fingerprint {
                        let _ = service.commit(|s| {
                            s.freeze_ssh_environment(
                                &env.env_id,
                                "host_fingerprint_changed_on_renew",
                                now,
                            )
                        });
                        return Err(OrchestrationError::new(
                            ErrorCode::Conflict,
                            false,
                            "orch.error.sshHostFingerprintChanged",
                        ));
                    }
                    service.commit(|s| {
                        let (val, seq) =
                            s.commit_ssh_lease_renewal(&remote_execution_id, expires_at_ms, now)?;
                        s.idempotency_commit(
                            &principal_key,
                            &req.command,
                            &req.request_id,
                            &remote_execution_id,
                            &val,
                        )?;
                        Ok((seq, val, None))
                    })
                }
            }
        }
        "ssh.exec_reconcile" => {
            let remote_execution_id = req_str(&req.params, "remoteExecutionId")?;
            let request_stop = req
                .params
                .get("requestStop")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let (env, _run_id, _task_id, _state, remote_cmd_id, _cur_exp) =
                service.commit(|s| {
                    super::command_authority::verify_live_mutation(service, &req.command, epoch)?;
                    s.lookup_ssh_execution_for_transport(&remote_execution_id)
                })?;

            // NEVER trust caller-supplied `stopProof.verifiedStopped` or `hostFingerprint`!
            // Always query the trusted SSH transport for THIS exact remote execution!
            match transport.probe_or_stop_execution(
                &env,
                &remote_execution_id,
                &remote_cmd_id,
                request_stop,
            )? {
                SshProbeOutcome::HostFingerprintMismatch {
                    observed_fingerprint,
                } => {
                    let _ = service.commit(|s| {
                        s.freeze_ssh_environment(
                            &env.env_id,
                            "host_fingerprint_changed_on_reconcile",
                            now,
                        )
                    });
                    Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.sshHostFingerprintChanged",
                    )
                    .with_details(json!({
                        "envId": env.env_id,
                        "observedFingerprint": observed_fingerprint,
                        "frozen": true
                    })))
                }
                SshProbeOutcome::Status {
                    observed_fingerprint,
                    remote_execution_id: probed_id,
                    stopped,
                    exit_code,
                    evidence,
                } => {
                    if observed_fingerprint != env.host_fingerprint {
                        let _ = service.commit(|s| {
                            s.freeze_ssh_environment(
                                &env.env_id,
                                "host_fingerprint_changed_on_reconcile",
                                now,
                            )
                        });
                        return Err(OrchestrationError::new(
                            ErrorCode::Conflict,
                            false,
                            "orch.error.sshHostFingerprintChanged",
                        ));
                    }
                    if probed_id != remote_execution_id {
                        return Err(OrchestrationError::new(
                            ErrorCode::EffectUnknown,
                            false,
                            "orch.error.sshExecutionIdMismatch",
                        ));
                    }
                    let trusted_proof = SshStopProof {
                        verified_stopped: stopped,
                        exit_code,
                        checked_at_ms: now,
                        host_fingerprint: observed_fingerprint,
                        evidence: Some(evidence),
                    };
                    service.commit(|s| {
                        let (val, seq) = s.reconcile_ssh_execution_after_verify(
                            principal,
                            &remote_execution_id,
                            &trusted_proof,
                            now,
                        )?;
                        s.idempotency_commit(
                            &principal_key,
                            &req.command,
                            &req.request_id,
                            &remote_execution_id,
                            &val,
                        )?;
                        Ok((seq, val, None))
                    })
                }
            }
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.unknownCommand",
        )),
    }
}

pub(super) fn dispatch_p3_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
    match req.command.as_str() {
        "remote.settings_get" => {
            let switches = store.load_p3_switches();
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                serde_json::to_value(switches).unwrap_or(Value::Null),
                None,
                "p3-settings".into(),
            ))
        }
        "remote.settings_update" => {
            let ssh = req.params.get("sshEnvEnabled").and_then(Value::as_bool);
            let im = req.params.get("imBotEnabled").and_then(Value::as_bool);
            let mcp = req
                .params
                .get("externalMcpEnabled")
                .and_then(Value::as_bool);
            let (next, seq) = store.update_p3_switches(principal, ssh, im, mcp, now)?;
            Ok((
                seq,
                serde_json::to_value(next).unwrap_or(Value::Null),
                None,
                "p3-settings".into(),
            ))
        }
        "ssh.env_register" => {
            let input: SshEnvironmentRegistration = parse_params(&req.params)?;
            let id = input.env_id.clone();
            let (val, seq) = store.register_ssh_environment(principal, &input, now)?;
            Ok((seq, val, None, id))
        }
        "ssh.env_list" => {
            let val = store.list_ssh_environments()?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((seq, val, None, "ssh-envs".into()))
        }
        "ssh.exec_start" | "ssh.exec_renew" | "ssh.exec_reconcile" => {
            // Must always go through `execute_ssh_verified_service` with trusted SSH transport!
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.sshTransportNotConfigured",
            ))
        }
        "ssh.exec_disconnect" => {
            let remote_execution_id = req_str(&req.params, "remoteExecutionId")?;
            let reason = req
                .params
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("transport_disconnected");
            let (val, seq) =
                store.mark_ssh_execution_disconnected(&remote_execution_id, reason, now)?;
            Ok((seq, val, None, remote_execution_id))
        }
        "im.policy_set" => {
            let input: ImPolicyInput = parse_params(&req.params)?;
            let id = input.id.clone();
            let (val, seq) = store.upsert_im_policy(principal, &input, now)?;
            Ok((seq, val, None, id))
        }
        "im.policy_list" => {
            let val = store.list_im_policies()?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((seq, val, None, "im-policies".into()))
        }
        "im.ingest" => {
            let msg: ImInboundMessage = parse_params(&req.params)?;
            let id = format!("{}:{}:{}", msg.platform, msg.channel_id, msg.message_id);
            let (val, seq) = store.ingest_im_message(principal, &msg, now)?;
            Ok((seq, val, None, id))
        }
        "mcp.grant_create" => {
            let input: ExternalMcpGrantInput = parse_params(&req.params)?;
            let (val, seq) = store.create_external_mcp_grant(principal, &input, now)?;
            let id = val["grantId"].as_str().unwrap_or("mcp").to_string();
            Ok((seq, val, None, id))
        }
        "mcp.grant_revoke" => {
            let grant_id = req_str(&req.params, "grantId")?;
            let (val, seq) = store.revoke_external_mcp_grant(principal, &grant_id, now)?;
            Ok((seq, val, None, grant_id))
        }
        "mcp.grant_list" => {
            let val = store.list_external_mcp_grants()?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((seq, val, None, "mcp-grants".into()))
        }
        "mcp.server_status" => {
            let enabled = store.load_p3_switches().external_mcp_enabled;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                json!({ "enabled": enabled, "running": false, "address": null }),
                None,
                "mcp-status".into(),
            ))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.unknownCommand",
        )),
    }
}
