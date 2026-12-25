//! Extended command dispatch for P1 & P2 wire commands (§3.2 / TASK-16–23).

use super::automation_rt::{PrPollSnapshot, TriggerRegistration};
use super::checkpoints::{RestoreMode, capture_git_checkpoint};
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::db_qualification::engine_ro_policies;
use super::dispatch_cmd::{DispatchHostContext, parse_params, req_str};
use super::domain_p2::check_hard_forbidden_action;
use super::executor::EphemeralSecretFilter;
use super::github_pr::{guard_pr_action, preview_manual_pr_plan};
use super::handoff::HandoffItem;
use super::policy::SensitivityLabel;
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn dispatch_extended_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    host: &DispatchHostContext,
) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
    match req.command.as_str() {
        "handoff.prepare" => {
            let source_task_id = req_str(&req.params, "sourceTaskId")?;
            let source_revision = req
                .params
                .get("sourceRevision")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let target_thread = req_str(&req.params, "targetThread")?;
            let budget_bytes = req
                .params
                .get("budgetBytes")
                .and_then(Value::as_u64)
                .unwrap_or(16_384) as usize;
            let items: Vec<HandoffItem> = req
                .params
                .get("items")
                .map(parse_params)
                .transpose()?
                .unwrap_or_default();
            let filter = EphemeralSecretFilter::new(1, vec![]);
            let preview = store.prepare_stored_handoff(
                &source_task_id,
                source_revision,
                &target_thread,
                &items,
                SensitivityLabel::Internal,
                budget_bytes,
                &filter,
                now,
            )?;
            let seq = store.watermark_seq().unwrap_or(0);
            let hid = preview.handoff_id.clone();
            Ok((
                seq,
                serde_json::to_value(preview).unwrap_or(Value::Null),
                Some("confirm_handoff"),
                hid,
            ))
        }
        "handoff.confirm" => {
            if let Some(handoff_id) = req.params.get("handoffId").and_then(Value::as_str) {
                let target = req_str(&req.params, "targetThread")?;
                let preview_hash = req_str(&req.params, "previewHash")?;
                let run_id = req_str(&req.params, "runId")?;
                let mode = req
                    .params
                    .get("deliveryMode")
                    .and_then(Value::as_str)
                    .unwrap_or("native");
                let (state, seq) = store.confirm_and_deliver_handoff(
                    principal.role,
                    &principal.subject,
                    handoff_id,
                    &target,
                    &preview_hash,
                    mode,
                    &run_id,
                    now,
                )?;
                Ok((
                    seq,
                    json!({ "handoffId": handoff_id, "deliveryState": state }),
                    None,
                    handoff_id.to_string(),
                ))
            } else {
                // Simple task-level handoff confirmation fallback for desktop UI card.
                if principal.role != PrincipalRole::Human {
                    return Err(OrchestrationError::new(
                        ErrorCode::HumanRequired,
                        false,
                        "orch.error.humanRequired",
                    ));
                }
                let task_id = req_str(&req.params, "taskId")?;
                let seq = store
                    .append_event(
                        None,
                        &task_id,
                        1,
                        "handoff.confirmed",
                        &json!({ "taskId": task_id }),
                        now,
                    )
                    .map_err(|e| super::scheduler::store_msg_err(&e))?;
                Ok((
                    seq,
                    json!({ "taskId": task_id, "state": "confirmed" }),
                    None,
                    task_id,
                ))
            }
        }
        "checkpoint.capture" => {
            let repo_root = req_str(&req.params, "repoRoot")?;
            let thread_id = req_str(&req.params, "threadId")?;
            let turn_id = req_str(&req.params, "turnId")?;
            let quota = req
                .params
                .get("quota")
                .and_then(Value::as_u64)
                .unwrap_or(20) as usize;
            let cp = capture_git_checkpoint(Path::new(&repo_root), &thread_id, &turn_id, quota)?;
            store.record_checkpoint(Path::new(&repo_root), &cp, now)?;
            let seq = store
                .append_event(
                    None,
                    &thread_id,
                    1,
                    "checkpoint.captured",
                    &serde_json::to_value(&cp).unwrap_or(Value::Null),
                    now,
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            Ok((
                seq,
                serde_json::to_value(cp).unwrap_or(Value::Null),
                None,
                thread_id,
            ))
        }
        "checkpoint.restore" => {
            let repo_root = req_str(&req.params, "repoRoot")?;
            let tree_oid = req_str(&req.params, "treeOid")?;
            let target_dir = req
                .params
                .get("targetDir")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(Path::new);
            let mode = match req.params.get("mode").and_then(Value::as_str) {
                Some("in_place") => RestoreMode::InPlace,
                _ => RestoreMode::NewWorktree,
            };
            let confirmed_preview_hash = req
                .params
                .get("confirmedPreviewHash")
                .and_then(Value::as_str);
            let managed_base = host
                .data_dir
                .as_ref()
                .map(|d| d.join("checkpoint-restores"))
                .unwrap_or_else(|| std::env::temp_dir().join("taomni-checkpoint-restores"));
            // CR-04: Core verifies completeness, active processes, shared checkout & dirty edits authoritatively.
            let restored = store.restore_git_checkpoint_verified(
                Path::new(&repo_root),
                &tree_oid,
                mode,
                target_dir,
                confirmed_preview_hash,
                &managed_base,
            )?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((seq, json!({ "restoredPath": restored }), None, tree_oid))
        }
        "pr.preview" => {
            let repo_root = req_str(&req.params, "repoRoot")?;
            let base_ref = req_str(&req.params, "baseRef")?;
            let title = req_str(&req.params, "title")?;
            if let Some(act) = req.params.get("action").and_then(Value::as_str) {
                guard_pr_action(act)?;
            }
            let preview = preview_manual_pr_plan(Path::new(&repo_root), &base_ref, &title)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                serde_json::to_value(preview).unwrap_or(Value::Null),
                None,
                repo_root,
            ))
        }
        "budget.set" => {
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let scope_key = req_str(&req.params, "scopeKey")?;
            let limit_nano: u128 = req_str(&req.params, "limitNano")?.parse().map_err(|_| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidBudget")
            })?;
            let reset_at = req.params.get("resetAtMs").and_then(Value::as_i64);
            store.set_budget_policy(&scope_key, limit_nano, reset_at, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                json!({ "scopeKey": scope_key, "limitNano": limit_nano.to_string() }),
                None,
                scope_key,
            ))
        }
        "budget.status" => {
            let scope_key = req_str(&req.params, "scopeKey")?;
            let st = store.query_budget_status(&scope_key)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                serde_json::to_value(st).unwrap_or(Value::Null),
                None,
                scope_key,
            ))
        }
        "trigger.register" => {
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let reg: TriggerRegistration = parse_params(&req.params)?;
            let id = reg.id.clone();
            store.register_automation_trigger(&reg, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                json!({ "triggerId": id, "registered": true }),
                None,
                id,
            ))
        }
        "trigger.fire" => {
            let trigger_id = req_str(&req.params, "triggerId")?;
            let slot_sec = req
                .params
                .get("slotSec")
                .and_then(Value::as_i64)
                .unwrap_or(now / 1000);
            // CR-12: Host computes overlap, credentials, and budget authoritatively — never trust client booleans!
            let cond = store.evaluate_trigger_host_conditions(&trigger_id, host.vault_locked)?;
            let outcome = store.fire_cron_trigger(
                &trigger_id,
                slot_sec,
                cond.active_run_exists,
                cond.credentials_ok,
                cond.budget_ok,
                now,
            )?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                serde_json::to_value(outcome).unwrap_or(Value::Null),
                None,
                trigger_id,
            ))
        }
        "pr.watch" => {
            let pr_key = req_str(&req.params, "prKey")?;
            if req.params.get("poll").is_some() {
                let poll: PrPollSnapshot = parse_params(&req.params["poll"])?;
                let res = store.reduce_pr_watch_tick(&pr_key, &poll, now)?;
                let seq = store.watermark_seq().unwrap_or(0);
                Ok((
                    seq,
                    serde_json::to_value(res).unwrap_or(Value::Null),
                    None,
                    pr_key,
                ))
            } else {
                let run_id = req_str(&req.params, "runId")?;
                let task_id = req_str(&req.params, "taskId")?;
                let host = req
                    .params
                    .get("host")
                    .and_then(Value::as_str)
                    .unwrap_or("github.com");
                let repo_id = req_str(&req.params, "repoId")?;
                let pr_number = req
                    .params
                    .get("prNumber")
                    .and_then(Value::as_i64)
                    .unwrap_or(1);
                let head_oid = req_str(&req.params, "headOid")?;
                let base_ref = req
                    .params
                    .get("baseRef")
                    .and_then(Value::as_str)
                    .unwrap_or("main");
                store.open_pr_watch(
                    &pr_key, &run_id, &task_id, host, &repo_id, pr_number, &head_oid, base_ref, now,
                )?;
                let seq = store.watermark_seq().unwrap_or(0);
                Ok((
                    seq,
                    json!({ "prKey": pr_key, "watching": true }),
                    None,
                    pr_key,
                ))
            }
        }
        "domain.execute" => {
            let action = req_str(&req.params, "action")?;
            check_hard_forbidden_action(&action, &req.params)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                json!({ "action": action, "policyChecked": true }),
                None,
                action,
            ))
        }
        "domain.probe" => {
            let seq = store.watermark_seq().unwrap_or(0);
            let db_policies = engine_ro_policies();
            Ok((
                seq,
                json!({
                    "databaseEngines": db_policies,
                    "forbiddenActions": [
                        "clipboard.read",
                        "hbase.shell",
                        "pr.merge",
                        "sockscap.execute",
                        "rdp.input",
                        "vnc.input",
                        "server.bind_wildcard",
                        "vault.fill_plaintext"
                    ]
                }),
                None,
                "domain-probe".into(),
            ))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unknownCommand",
        )),
    }
}
