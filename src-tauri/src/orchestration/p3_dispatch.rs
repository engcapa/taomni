//! P3 wire command dispatcher for SSH Remote Environments (TASK-24a), Bots/IM (TASK-24b),
//! and External MCP Grants (TASK-24c).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::dispatch_cmd::{parse_params, req_str};
use super::p3_external_mcp::ExternalMcpGrantInput;
use super::p3_im_bridge::{ImInboundMessage, ImPolicyInput};
use super::p3_ssh_env::{SshEnvironmentRegistration, SshStopProof};
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use serde_json::{Value, json};

/// Service-level entry for `ssh.exec_start` and `ssh.exec_reconcile`:
/// checks pinned host fingerprint and commits `frozen = 1` + `p3.ssh.frozen` PERMANENTLY
/// before returning `Err` on fingerprint mismatch (so `store.atomic` never rolls back the freeze!).
pub(super) fn execute_ssh_verified_service(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    if service.is_vault_locked() {
        return Err(OrchestrationError::new(
            ErrorCode::VaultLocked,
            true,
            "orch.error.vaultLocked",
        ));
    }
    service
        .with_store(|s| super::admission::authorize(s, principal, req).map_err(|e| e.message_key))
        .map_err(|_| {
            OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied")
        })?;

    match req.command.as_str() {
        "ssh.exec_start" => {
            let env_id = req_str(&req.params, "envId")?;
            let presented_fp = req_str(&req.params, "presentedHostFingerprint")?;
            let run_id = req_str(&req.params, "runId")?;
            let task_id = req_str(&req.params, "taskId")?;
            let dispatch_id = req_str(&req.params, "dispatchId")?;
            let lease_epoch = req
                .params
                .get("leaseEpoch")
                .and_then(Value::as_i64)
                .unwrap_or(1);
            let ttl_ms = req.params.get("ttlMs").and_then(Value::as_i64);

            let (matched, frozen, freeze_reason) =
                service.commit(|s| s.check_ssh_env_fingerprint(&env_id, &presented_fp))?;
            if !matched {
                let _ = service
                    .commit(|s| s.freeze_ssh_environment(&env_id, "host_fingerprint_changed", now));
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshHostFingerprintChanged",
                )
                .with_details(json!({ "envId": env_id, "frozen": true })));
            }
            if frozen {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshEnvironmentFrozen",
                )
                .with_details(json!({ "envId": env_id, "reason": freeze_reason })));
            }
            let (rec, seq) = service.commit(|s| {
                s.start_ssh_execution_after_verify(
                    principal,
                    &env_id,
                    &run_id,
                    &task_id,
                    &dispatch_id,
                    lease_epoch,
                    ttl_ms,
                    now,
                )
            })?;
            Ok((seq, serde_json::to_value(rec).unwrap_or(Value::Null), None))
        }
        "ssh.exec_reconcile" => {
            let remote_execution_id = req_str(&req.params, "remoteExecutionId")?;
            let proof: SshStopProof =
                parse_params(req.params.get("stopProof").unwrap_or(&req.params))?;
            let env_id: String = service.commit(|s| {
                s.conn
                    .query_row(
                        "SELECT env_id FROM p3_ssh_executions WHERE remote_execution_id = ?1",
                        [&remote_execution_id],
                        |r| r.get(0),
                    )
                    .map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::NotFound,
                            false,
                            "orch.error.sshExecutionNotFound",
                        )
                    })
            })?;
            let (matched, _, _) = service
                .commit(|s| s.check_ssh_env_fingerprint(&env_id, &proof.host_fingerprint))?;
            if !matched {
                let _ = service.commit(|s| {
                    s.freeze_ssh_environment(&env_id, "host_fingerprint_changed_on_reconcile", now)
                });
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.sshHostFingerprintChanged",
                )
                .with_details(json!({ "envId": env_id, "frozen": true })));
            }
            let (val, seq) = service.commit(|s| {
                s.reconcile_ssh_execution_after_verify(principal, &remote_execution_id, &proof, now)
            })?;
            Ok((seq, val, None))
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
        "ssh.exec_start" => {
            // Direct fallback when called without service wrapper.
            let env_id = req_str(&req.params, "envId")?;
            let run_id = req_str(&req.params, "runId")?;
            let task_id = req_str(&req.params, "taskId")?;
            let dispatch_id = req_str(&req.params, "dispatchId")?;
            let lease_epoch = req
                .params
                .get("leaseEpoch")
                .and_then(Value::as_i64)
                .unwrap_or(1);
            let ttl_ms = req.params.get("ttlMs").and_then(Value::as_i64);
            let (rec, seq) = store.start_ssh_execution_after_verify(
                principal,
                &env_id,
                &run_id,
                &task_id,
                &dispatch_id,
                lease_epoch,
                ttl_ms,
                now,
            )?;
            let id = rec.remote_execution_id.clone();
            Ok((
                seq,
                serde_json::to_value(rec).unwrap_or(Value::Null),
                None,
                id,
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
        "ssh.exec_reconcile" => {
            let remote_execution_id = req_str(&req.params, "remoteExecutionId")?;
            let proof: SshStopProof =
                parse_params(req.params.get("stopProof").unwrap_or(&req.params))?;
            let (val, seq) = store.reconcile_ssh_execution_after_verify(
                principal,
                &remote_execution_id,
                &proof,
                now,
            )?;
            Ok((seq, val, None, remote_execution_id))
        }
        "im.policy_set" => {
            let input: ImPolicyInput = parse_params(&req.params)?;
            let id = input.id.clone();
            let (val, seq) = store.upsert_im_policy(principal, &input, now)?;
            Ok((seq, val, None, id))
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
        _ => Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.unknownCommand",
        )),
    }
}
