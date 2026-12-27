//! Extended command dispatch for P1 & P2 wire commands (§3.2 / TASK-16–23).

use super::automation_rt::TriggerRegistration;
use super::checkpoints::{
    RestoreMode, capture_git_checkpoint, create_multi_model_race_in_store, load_race_contestants,
    select_race_winner,
};
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::db_qualification::engine_ro_policies;
use super::dispatch_cmd::{DispatchHostContext, parse_params, req_str};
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
        "handover.decide" => store.decide_mobile_handover(principal, &req.params, now),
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
            // CR-13: Always require full prepared handoff verification (handoffId + targetThread
            // + previewHash + runId); never allow unverified `{ taskId }` bypass!
            let handoff_id = req_str(&req.params, "handoffId")?;
            let target = req_str(&req.params, "targetThread")?;
            let preview_hash = req_str(&req.params, "previewHash")?;
            let run_id = req_str(&req.params, "runId")?;
            let mode = req
                .params
                .get("deliveryMode")
                .and_then(Value::as_str)
                .unwrap_or("native");
            let (state, delivery_id, seq) = store.confirm_and_deliver_handoff(
                principal.role,
                &principal.subject,
                &handoff_id,
                &target,
                &preview_hash,
                mode,
                &run_id,
                now,
            )?;
            Ok((
                seq,
                json!({ "handoffId": handoff_id, "deliveryState": state, "deliveryId": delivery_id }),
                None,
                handoff_id,
            ))
        }
        "handoff.ack" => {
            // R4-04: Explicit recipient proof bound to active target principal, Run, thread,
            // exact deliveryId, consumerGeneration, and consumed mailbox delivery.
            let handoff_id = req_str(&req.params, "handoffId")?;
            let recipient_thread = req_str(&req.params, "recipientThread")?;
            let delivery_id = req_str(&req.params, "deliveryId")?;
            let consumer_generation = req
                .params
                .get("consumerGeneration")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
            let seq = store.acknowledge_handoff_delivery(
                principal,
                &handoff_id,
                &recipient_thread,
                &delivery_id,
                consumer_generation,
                now,
            )?;
            Ok((
                seq,
                json!({
                    "handoffId": handoff_id,
                    "deliveryId": delivery_id,
                    "consumerGeneration": consumer_generation,
                    "deliveryState": "injected"
                }),
                None,
                handoff_id,
            ))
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
            let dry_run = req
                .params
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if dry_run {
                let target = target_dir.unwrap_or_else(|| Path::new(&repo_root));
                let preview = store.preview_git_checkpoint_restore(
                    Path::new(&repo_root),
                    &tree_oid,
                    target,
                )?;
                let seq = store.watermark_seq().unwrap_or(0);
                return Ok((
                    seq,
                    serde_json::to_value(preview).unwrap_or(Value::Null),
                    None,
                    tree_oid,
                ));
            }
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
            let reset_at = req
                .params
                .get("resetAtMs")
                .filter(|v| !v.is_null())
                .map(|v| {
                    v.as_i64().ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidBudget",
                        )
                    })
                })
                .transpose()?;
            if let Some(expected) = req.params.get("renewExpectedResetAtMs") {
                let expected = expected.as_i64().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    )
                })?;
                let next = reset_at.ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    )
                })?;
                // Renewal changes only the cycle, never the existing native
                // turn cap/strictness or account/provider/env selectors.
                if req.params.as_object().is_none_or(|p| {
                    p.keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "scopeKey" | "limitNano" | "resetAtMs" | "renewExpectedResetAtMs"
                        )
                    })
                }) {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    ));
                }
                if host.vault_locked {
                    return Err(OrchestrationError::new(
                        ErrorCode::VaultLocked,
                        false,
                        "orch.error.vaultEpochChanged",
                    ));
                }
                store
                    .renew_budget_policy(principal, &scope_key, expected, next, limit_nano, now)?;
                let seq = store.watermark_seq().unwrap_or(0);
                return Ok((
                    seq,
                    super::run_budget::status(store, &scope_key)?,
                    None,
                    scope_key,
                ));
            }
            super::run_budget::configure(store, &scope_key, limit_nano, &req.params)?;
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
            let st = super::run_budget::status(store, &scope_key)?;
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
            let id = req_str(&req.params, "id")?;
            if let Some(value) = req.params.get("enabled") {
                let enabled = value.as_bool().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidTrigger",
                    )
                })?;
                let changed=store.conn.execute("UPDATE automation_triggers SET enabled=?1,updated_at_ms=?2 WHERE id=?3 AND owner=?4",
                    rusqlite::params![enabled,now,id,principal.subject]).map_err(|e|super::scheduler::store_err("toggle trigger",e))?;
                if changed != 1 {
                    return Err(OrchestrationError::new(
                        ErrorCode::NotFound,
                        false,
                        "orch.error.triggerNotFound",
                    ));
                }
                store.set_trigger_enabled(&id, enabled, now)?;
                return Ok((
                    store.watermark_seq().unwrap_or(0),
                    json!({"triggerId":id,"enabled":enabled}),
                    None,
                    id,
                ));
            }
            if req.params.get("secret").is_some() {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.vaultRefRequired",
                ));
            }
            let mut input = req.params.clone();
            input["owner"] = json!(principal.subject);
            let reg: TriggerRegistration = parse_params(&input)?;
            if reg.id.is_empty()
                || reg.id.len() > 128
                || !reg
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidTrigger",
                ));
            }
            if !matches!(reg.kind.as_str(), "webhook" | "cron")
                || (reg.kind == "cron"
                    && !super::automation_loop::valid_schedule(&reg.schedule, &reg.timezone))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidTrigger",
                ));
            }
            let id = reg.id.clone();
            store.register_automation_trigger(&reg, now)?;
            if reg.kind == "webhook" {
                let reference = req_str(&req.params, "secretRef")?;
                if !reference
                    .strip_prefix("vault:")
                    .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.vaultRefRequired",
                    ));
                }
                store.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.secretRef',?2) WHERE id=?1",
                    rusqlite::params![id,reference]).map_err(|e|super::scheduler::store_err("bind webhook Vault reference",e))?;
            }
            // A recurring template explicitly binds either its own budget
            // or the originating Run budget. Only Core's persisted Run owner,
            // project and provider can establish the latter binding.
            let own_scope = format!("trigger:{id}");
            let budget_scope = req
                .params
                .get("budgetScopeKey")
                .map(|v| {
                    v.as_str().ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidBudget",
                        )
                    })
                })
                .transpose()?
                .unwrap_or(&own_scope);
            if budget_scope != own_scope {
                let origin = budget_scope.strip_prefix("run:").ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.delegateBudgetScopeDenied",
                    )
                })?;
                let allowed:bool=store.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND coordinator_principal=?2 AND project_id=?3 AND lead_agent=?4 AND state='active')",
                    rusqlite::params![origin,principal.subject,reg.project_id,reg.lead_agent],|r|r.get(0)
                ).map_err(|e|super::scheduler::store_err("verify automation budget origin",e))?;
                if !allowed {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.delegateBudgetScopeDenied",
                    ));
                }
            }
            store.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.budgetScopeKey',?2) WHERE id=?1",
                rusqlite::params![id,budget_scope]).map_err(|e|super::scheduler::store_err("bind automation budget scope",e))?;
            if let Some(raw) = req.params.get("estimatedTurnNano") {
                let estimate = raw
                    .as_str()
                    .and_then(|n| n.parse::<u128>().ok())
                    .filter(|n| *n > 0 && *n <= 999_999_999_999_999_999)
                    .ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidBudget",
                        )
                    })?;
                let mode = req.params["turnMode"].as_str().unwrap_or("strict");
                if !matches!(mode, "reserve" | "strict") {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    ));
                }
                store.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano',?2,'$.turnMode',?3) WHERE id=?1",
                    rusqlite::params![id,estimate.to_string(),mode]).map_err(|e|super::scheduler::store_err("bind trigger budget",e))?;
            }
            if budget_scope != own_scope && req.params.get("estimatedTurnNano").is_some() {
                let raw: String = store
                    .conn
                    .query_row(
                        "SELECT config_json FROM automation_triggers WHERE id=?1",
                        [&id],
                        |r| r.get(0),
                    )
                    .map_err(|e| {
                        super::scheduler::store_err("read automation origin contract", e)
                    })?;
                let config =
                    serde_json::from_str(&raw).map_err(|_| super::automation_budget::denied())?;
                super::automation_budget::template_valid(
                    store,
                    &id,
                    &principal.subject,
                    &reg.project_id,
                    &config,
                )?;
            }
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                json!({ "triggerId": id, "registered": true, "budgetScopeKey": budget_scope,
                    "budgetReady": store.evaluate_trigger_host_conditions(&id, host.vault_locked)?.budget_ok,
                    "credentialReady": store.evaluate_trigger_host_conditions(&id, host.vault_locked)?.credentials_ok }),
                None,
                id,
            ))
        }
        "trigger.fire" => {
            let trigger_id = req_str(&req.params, "triggerId")?;
            use rusqlite::OptionalExtension;
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let row:Option<(String,String,bool)>=store.conn.query_row(
                "SELECT timezone,schedule,enabled FROM automation_triggers WHERE id=?1 AND kind='cron' AND owner=?2",
                rusqlite::params![trigger_id,principal.subject], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            ).optional().map_err(|e|super::scheduler::store_err("read owned trigger",e))?;
            let (zone, schedule, enabled) = row.ok_or_else(|| {
                OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.triggerNotFound")
            })?;
            if !enabled {
                return Ok((
                    store.watermark_seq().unwrap_or(0),
                    json!(super::automation_rt::TriggerFireOutcome::Disabled),
                    None,
                    trigger_id,
                ));
            }
            let now = store.authorization_now(now);
            let slot_sec = super::automation_loop::evaluate_cron_due_slot(&schedule, &zone, now)
                .filter(|slot| {
                    req.params
                        .get("slotSec")
                        .is_none_or(|v| v.as_i64() == Some(*slot))
                })
                .ok_or_else(|| {
                    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.cronNotDue")
                })?;
            // CR-12: Host computes overlap, credentials, and budget authoritatively — never trust client booleans!
            let cond =
                store.evaluate_trigger_host_conditions_at(&trigger_id, host.vault_locked, now)?;
            let now = store.authorization_now(now);
            if super::automation_loop::evaluate_cron_due_slot(&schedule, &zone, now)
                != Some(slot_sec)
            {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.cronNotDue",
                ));
            }
            let latest =
                store.evaluate_trigger_host_conditions_at(&trigger_id, host.vault_locked, now)?;
            let now = store.authorization_now(now);
            if super::automation_loop::evaluate_cron_due_slot(&schedule, &zone, now)
                != Some(slot_sec)
            {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.cronNotDue",
                ));
            }
            let outcome = store.fire_cron_trigger(
                &trigger_id,
                slot_sec,
                latest.active_run_exists,
                cond.credentials_ok && latest.credentials_ok,
                cond.budget_ok && latest.budget_ok,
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
            // R3-12: Never accept caller-supplied `poll` snapshots on the wire; host automation_loop
            // polls GitHub REST endpoints authoritatively!
            if req.params.get("poll").is_some() {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.clientPollInjectionDenied",
                ));
            }
            let pr_key = req_str(&req.params, "prKey")?;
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
            if host != "github.com"
                || !super::pr_poll::valid_repo(&repo_id)
                || pr_number <= 0
                || pr_key != format!("{repo_id}#{pr_number}")
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidWatch",
                ));
            }
            match req
                .params
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("start")
            {
                mode @ ("pause" | "resume") => {
                    let paused = mode == "pause";
                    let changed=store.conn.execute("UPDATE pr_watches SET paused=?1,
                        pause_reason=CASE WHEN ?1 THEN 'manual' ELSE NULL END,
                        consecutive_read_failures=0,comment_only_streak=0,updated_at_ms=MAX(updated_at_ms+1,?2)
                        WHERE pr_key=?3 AND run_id=?4 AND task_id=?5 AND terminated=0 AND host='github.com' AND repo_id=?6 AND pr_number=?7",
                        rusqlite::params![paused,now,pr_key,run_id,task_id,repo_id,pr_number])
                        .map_err(|e|super::scheduler::store_err("toggle watch",e))?;
                    if changed != 1 {
                        return Err(OrchestrationError::new(
                            ErrorCode::NotFound,
                            false,
                            "orch.error.watchNotFound",
                        ));
                    }
                    // A resume also fences any untouched draft. Keep the
                    // stored polling deadline (including account rate-limit
                    // backoff) and require a fresh completed host poll.
                    store.supersede_pr_revision(&pr_key, now)?;
                    return Ok((
                        store.watermark_seq().unwrap_or(0),
                        json!({"prKey":pr_key,"watching":!paused}),
                        None,
                        pr_key,
                    ));
                }
                "start" => {}
                _ => {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidWatch",
                    ));
                }
            }
            let head_oid = req_str(&req.params, "headOid")?;
            let base_ref = req
                .params
                .get("baseRef")
                .and_then(Value::as_str)
                .unwrap_or("main");
            store.verify_watch_checkout(&run_id, &repo_id, &head_oid)?;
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
        "race.create" => {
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
            let run_id = req_str(&req.params, "runId")?;
            let repo_root = req_str(&req.params, "repoRoot")?;
            let base_ref = req
                .params
                .get("baseRef")
                .and_then(Value::as_str)
                .unwrap_or("main");
            let objective = req_str(&req.params, "objective")?;
            let models: Vec<String> = req
                .params
                .get("models")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let budget_nano: u128 = req
                .params
                .get("perModelBudgetNano")
                .and_then(Value::as_str)
                .unwrap_or("1000000000")
                .parse()
                .map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    )
                })?;
            let wt_base = host
                .data_dir
                .as_ref()
                .map(|d| d.join("race-worktrees"))
                .unwrap_or_else(|| std::env::temp_dir().join("taomni-race-worktrees"));
            let race = create_multi_model_race_in_store(
                store,
                &wt_base,
                Path::new(&repo_root),
                &run_id,
                base_ref,
                &objective,
                &models,
                budget_nano,
                now,
            )?;
            let seq = store.watermark_seq().unwrap_or(0);
            let rid = race.race_id.clone();
            Ok((
                seq,
                serde_json::to_value(race).unwrap_or(Value::Null),
                None,
                rid,
            ))
        }
        "race.select" => {
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let race_id = req_str(&req.params, "raceId")?;
            let winner_task_id = req_str(&req.params, "winnerTaskId")?;
            let contestants = load_race_contestants(store, &race_id)?;
            let receipt = select_race_winner(store, &race_id, &winner_task_id, &contestants, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                serde_json::to_value(receipt).unwrap_or(Value::Null),
                None,
                race_id,
            ))
        }
        "domain.execute" => {
            let result =
                super::domain_dispatch::execute_domain_command(store, principal, req, now, host)?;
            let action = req
                .params
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("domain")
                .to_string();
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((seq, result, None, action))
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
        _ => super::p3_dispatch::dispatch_p3_command(store, principal, req, now),
    }
}
