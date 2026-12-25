//! Extended command dispatch for P1 & P2 wire commands (§3.2 / TASK-16–23).

use super::checkpoints::{RestoreMode, capture_git_checkpoint, restore_git_checkpoint};
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::db_qualification::engine_ro_policies;
use super::dispatch_cmd::{parse_params, req_str};
use super::executor::EphemeralSecretFilter;
use super::github_pr::{guard_pr_action, preview_manual_pr_plan};
use super::handoff::HandoffItem;
use super::policy::SensitivityLabel;
use super::store::OrchestrationStore;
use super::worktrees::CheckpointCompleteness;
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn dispatch_extended_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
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
            let target_dir = req_str(&req.params, "targetDir")?;
            let mode = match req.params.get("mode").and_then(Value::as_str) {
                Some("in_place") => RestoreMode::InPlace,
                _ => RestoreMode::NewWorktree,
            };
            let completeness = match req.params.get("completeness").and_then(Value::as_str) {
                Some("partial") => CheckpointCompleteness::Partial,
                _ => CheckpointCompleteness::Complete,
            };
            let has_active = req
                .params
                .get("hasActiveProcess")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let restored = restore_git_checkpoint(
                Path::new(&repo_root),
                &tree_oid,
                completeness,
                mode,
                has_active,
                Path::new(&target_dir),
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
