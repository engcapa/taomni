//! Command dispatch implementation for `OrchestrationService` (§3.2).

use super::command_authority::{is_read_only_command, requires_unlocked_vault};
use super::contract::{
    AckMailParams, AnswerQuestionParams, AskQuestionParams, AuthenticatedPrincipal,
    CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError, OrchestrationRequest,
    PrincipalRole, SendMailParams, WorkerDoneParams,
};
use super::scheduler::IdempotencyCheck;
use super::store::OrchestrationStore;
use serde_json::{Value, json};

#[path = "slot_settings.rs"]
mod slot_settings;

#[path = "task_gate.rs"]
pub(super) mod task_gate;

#[derive(Clone)]
pub(super) struct DispatchHostContext {
    pub diagnostic_read: Option<super::worker_sessions::diagnosis::Evidence>,
    #[cfg(target_os = "linux")]
    pub worktree_inputs: std::sync::Arc<super::worktree_mgr::inputs::Reviews>,
    pub acp_documents: std::sync::Arc<super::acp_document::Reviews>,
    pub period_approval:
        Option<Box<super::billing_receipts::entitlement::boundary::period_scan::Approval>>,
    pub vault_locked: bool,
    pub vault_epoch: u64,
    pub instance_id: String,
    pub data_dir: Option<std::path::PathBuf>,
    pub resolved_settings_proxy: Result<Option<String>, String>,
    pub desktop_actions: std::sync::Arc<super::domain_exec::DesktopActions>,
    pub core_plugins:
        std::sync::Arc<std::sync::Mutex<super::domain_gates::CorePluginCommandRegistry>>,
    pub previews: std::sync::Arc<super::preview_server::Previews>,
    pub live_plugins: Option<std::sync::Arc<crate::plugin::PluginRegistry>>,
}

pub(super) fn dispatch_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    pin: Option<Result<(String, String), OrchestrationError>>,
    host: &DispatchHostContext,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    // The private preview uses the writer and Vault guards, but a retry
    // must re-authorize its batch. Never cache or replay the previous count.
    let cache_receipt = !is_read_only_command(&req.command) && req.command != "handoff.omitted";
    // Check the entire transport identity before idempotency lookup. A
    // cached restore or race receipt may include private worktree paths.
    let main_owner =
        principal == &AuthenticatedPrincipal::desktop_human("main", principal.authenticated_at_ms);
    let historical_review = req.requests_historical_review();
    if !main_owner
        && (historical_review
            || matches!(
                req.command.as_str(),
                "handoff.prepare"
                    | "handoff.omitted"
                    | "handoff.confirm"
                    | "checkpoint.capture"
                    | "checkpoint.restore"
                    | "race.create"
                    | "race.select"
            ))
    {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.roleDenied",
        ));
    }
    // R3-06: Vault lock blocks mutating creation/approval/execution commands with zero side effects,
    // while still permitting read-only queries and emergency safety stops/revocations.
    if host.vault_locked && requires_unlocked_vault(&req.command) {
        return Err(OrchestrationError::new(
            ErrorCode::VaultLocked,
            true,
            "orch.error.vaultLocked",
        ));
    }
    if historical_review && req.params["generation"].as_str() != Some(store.generation()) {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    if req.command == "im.ingest" {
        store.authorize_im_ingest(principal, &parse_params(&req.params)?)?;
    }
    // Domain authority is mutable even within one authenticated dispatch. Do
    // not let a committed request ID bypass revocation or a narrowed scope.
    task_gate::authorize(store, principal, req, &host.instance_id, host.vault_epoch)?;
    let race_start = (req.command == "race.create")
        .then(|| super::races::start::Start::review(store, &req.params))
        .transpose()?;
    let origin = super::plan_continuation::validate(store, principal, req)?;
    let domain_binding = if req.command == "domain.execute" {
        Some(super::domain_replay::current_binding(
            store, principal, req, host, now,
        )?)
    } else {
        None
    };
    if cache_receipt {
        match store.idempotency_check(
            &format!("{}:{}", principal.channel, principal.subject),
            &req.command,
            &req.request_id,
            &req.params,
            now,
        )? {
            IdempotencyCheck::Cached(_)
                if req.command == "run.retention" && req.params["mode"] == "preview" =>
            {
                // Never reissue an expired or consumed deletion preview from the request cache.
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.retentionReviewRequired",
                ));
            }
            // The former review may be expired, replaced, rejected or belong
            // to a different Vault epoch. Never replay a preview as current.
            IdempotencyCheck::Cached(_) if req.command == "handoff.prepare" => {
                return Err(OrchestrationError::new(
                    ErrorCode::PreviewStale,
                    false,
                    "orch.error.previewStale",
                ));
            }
            IdempotencyCheck::Cached(_) if req.command == "usage.billing_import" => {
                // The identity may be revoked, superseded or restored in a new generation.
                let (seq, value, _, _) =
                    store.import_statement(principal, &req.params, host.vault_locked, now)?;
                return Ok((seq, value, Some("idempotent_replay")));
            }
            IdempotencyCheck::Cached(val) => {
                if let Some(start) = &race_start {
                    start.replay(store, principal, &req.request_id, &val)?;
                }
                if req.command == "race.select" {
                    super::races::selection::replay(store, &req.params, &val)?;
                }
                if req.command == "mail.send" {
                    super::authority::mail::verify_message(store, &parse_params(&req.params)?)?;
                }
                if req.command == "mail.check" {
                    super::authority::mail::verify_cached_inbox(
                        store,
                        principal.run_id.as_deref().unwrap_or_default(),
                        &req_str(&req.params, "mailboxId")?,
                        &val,
                    )?;
                }
                super::handoff_release::validate_replay(store, principal, req, &val, now)?;
                if req.command == "settings.update" {
                    slot_settings::replay(store, principal, &req.params, host, &val)?;
                }
                let val = match &domain_binding {
                    Some(binding) => super::domain_replay::release(binding, val)?,
                    None => val,
                };
                if req.command == "domain.execute"
                    && matches!(
                        req.params["action"].as_str(),
                        Some("server.start" | "server.status")
                    )
                {
                    let id = req_str(&val, "serverId")?;
                    let state = host.previews.status(principal, &id, false)?;
                    return Ok((
                        store.watermark_seq().unwrap_or(0),
                        state,
                        Some("idempotent_replay"),
                    ));
                }
                let seq = store.watermark_seq().unwrap_or(0);
                return Ok((seq, val, Some("idempotent_replay")));
            }
            IdempotencyCheck::InFlight => {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    true,
                    "orch.error.requestInFlight",
                ));
            }
            IdempotencyCheck::Proceed => {}
        }
    }

    let (seq, result, next, entity_ref) = match req.command.as_str() {
        "run.plan" => super::plan_continuation::create(store, principal, req, now, pin, origin)?,
        "run.approve" => {
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let run_id = req_str(&req.params, "runId")?;
            let decision = req
                .params
                .get("decision")
                .and_then(Value::as_str)
                .unwrap_or("approve");
            let expected_project = req.params.get("expectedProjectId").and_then(Value::as_str);
            let expected_base = req.params.get("expectedBaseRef").and_then(Value::as_str);
            let approved_scope = req
                .params
                .get("approvedScope")
                .map(parse_params::<Vec<String>>)
                .transpose()?;
            if approved_scope.as_ref().is_some_and(|scope| {
                scope
                    .iter()
                    .any(|s| super::plans::is_optional_plan_scope(s))
            }) && (!super::domain_auth::is_desktop_human(principal)
                || principal.channel != "desktop:main")
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.invalidApprovedScope",
                ));
            }
            let branch_list = decision == "approve"
                && approved_scope
                    .as_ref()
                    .is_some_and(|scope| scope.iter().any(|v| v == "git.list_branches"));
            let owner_model = decision == "approve"
                && approved_scope
                    .as_ref()
                    .is_some_and(|scope| scope.iter().any(|s| s == "model.request"))
                && store.pending_owner_model(&run_id)?;
            if (branch_list || owner_model)
                && (host.vault_locked
                    || principal.audience != "taomni.orchestration.desktop"
                    || principal.device_id.as_deref() != Some("local-desktop")
                    || expected_project.is_none()
                    || expected_base.is_none())
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.invalidApprovedScope",
                ));
            }
            let input =
                super::worktree_mgr::inputs::approve(store, principal, &req.params, host, now)?;
            super::acp_document::approve(store, principal, req, host, now)?;
            if decision == "approve" {
                super::delegate_plan::approve(
                    store,
                    principal,
                    &run_id,
                    approved_scope.as_deref(),
                    req.params.get("delegateReview"),
                    now,
                )?;
            }
            let (count, seq) = store.approve_or_cancel_plan(
                &run_id,
                &principal.subject,
                decision,
                expected_project,
                expected_base,
                approved_scope.as_deref(),
                now,
            )?;
            if decision == "approve" {
                super::acp_peer::text_plan::remember(
                    store,
                    principal,
                    &run_id,
                    approved_scope.as_deref(),
                    req.params.get("acpPeerRef"),
                    now,
                )?;
            }
            let mut receipt = json!({
                "runId": run_id,
                "decision": decision,
                "affectedTasks": count
            });
            if decision == "approve"
                && approved_scope
                    .as_ref()
                    .is_some_and(|scope| scope.iter().any(|s| s == super::file_stat::LIST))
            {
                receipt["directoryApproved"] = json!(true);
            }
            if branch_list {
                receipt["branchListApproved"] = json!(true);
            }
            super::acp_document::receipt(&req.params, &mut receipt);
            if let Some(input) = input {
                receipt["worktreeInput"] = input;
            }
            (
                seq,
                receipt,
                Some(if decision == "approve" {
                    "observe_run"
                } else {
                    "plan_cancelled"
                }),
                run_id,
            )
        }
        "review.annotate" | "review.send" | "review.resolve" | "review.discard" => {
            let (task_id, seq) =
                store.review_command(&req.command, &req.params, &principal.subject, now)?;
            (seq, json!({"taskId":task_id}), None, task_id)
        }
        "review.diff" => {
            let task_id = req_str(&req.params, "taskId")?;
            let worktree_path = req_str(&req.params, "worktreePath")?;
            let base_commit = req_str(&req.params, "baseCommit")?;
            let file_path = req_str(&req.params, "filePath")?;
            let old_path = req.params.get("oldPath").and_then(Value::as_str);
            let remap_from = req
                .params
                .get("remapFromSnapshotId")
                .and_then(Value::as_str);
            let snap = super::diff_review::capture_git_diff_snapshot(
                store,
                &task_id,
                std::path::Path::new(&worktree_path),
                &base_commit,
                &file_path,
                old_path,
                now,
            )?;
            let remap = if let Some(prev) = remap_from {
                Some(store.remap_reviews_to_snapshot(&task_id, prev, &snap.snapshot_id, now)?)
            } else {
                None
            };
            let seq = store.watermark_seq().unwrap_or(0);
            (
                seq,
                json!({ "snapshot": snap, "remap": remap }),
                None,
                task_id,
            )
        }
        "review.viewed" => {
            let snapshot_id = req_str(&req.params, "snapshotId")?;
            let reviewed_blob = req_str(&req.params, "reviewedBlob")?;
            let ok = store.mark_snapshot_viewed(&snapshot_id, &reviewed_blob, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (
                seq,
                json!({ "snapshotId": snapshot_id, "viewed": ok }),
                None,
                snapshot_id,
            )
        }
        "run.create" => {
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
            let p: CreateRunParams = parse_params(&req.params)?;
            let (run_id, seq) = store.create_run(&principal.subject, &p, now)?;
            let res = json!({ "runId": run_id, "resolvedBase": p.base_ref, "state": "active" });
            (seq, res, Some("create_tasks"), run_id)
        }
        "run.list" => {
            let runs = store.list_runs_json()?;
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "runs": runs }), None, "runs".to_string())
        }
        "trigger.list" => {
            if principal.role != PrincipalRole::Human || !principal.channel.starts_with("desktop:")
            {
                return Err(OrchestrationError::new(
                    ErrorCode::Unauthorized,
                    false,
                    "orch.error.roleDenied",
                ));
            }
            let triggers = store.list_owned_automation_triggers(&principal.subject)?;
            (
                store.watermark_seq().unwrap_or(0),
                json!({"triggers":triggers}),
                None,
                "automation-triggers".into(),
            )
        }
        "run.retention" => store.retention(principal, req, now, host.vault_epoch)?,
        "run.archive" => {
            let run_id = req_str(&req.params, "runId")?;
            let seq = store.archive_run(&run_id, now)?;
            (
                seq,
                json!({ "runId": run_id, "state": "archived" }),
                None,
                run_id,
            )
        }
        "task.create" => {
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
            let p: CreateTaskParams = parse_params(&req.params)?;
            let (task_id, state, seq) = if p.spec.get("delegateUnder").is_some() {
                store.create_subcoordinator(principal, &p, now)?
            } else {
                store.create_task_for_principal(principal, &p, now)?
            };
            let res = json!({ "taskId": task_id, "state": state });
            (seq, res, Some("claim_or_observe"), task_id)
        }
        "task.list" => {
            let run_id = req
                .params
                .get("runId")
                .and_then(Value::as_str)
                .or(principal.run_id.as_deref());
            let tasks = store.list_tasks_json(run_id)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "tasks": tasks }), None, "tasks".to_string())
        }
        "task.progress" => {
            let task_id = req_str(&req.params, "taskId")?;
            let note = req_str(&req.params, "note")?;
            let bounded: String = note.chars().take(1024).collect();
            let updated = store
                .conn
                .execute(
                    "UPDATE tasks SET progress_note = ?2, revision = revision + 1, updated_at = ?3 WHERE id = ?1",
                    rusqlite::params![task_id, bounded, now],
                )
                .map_err(|e| super::scheduler::store_err("update progress_note failed", e))?;
            if updated == 0 {
                return Err(OrchestrationError::new(
                    ErrorCode::NotFound,
                    false,
                    "orch.error.taskNotFound",
                ));
            }
            let seq = store
                .append_event(
                    principal.run_id.as_deref(),
                    &task_id,
                    1,
                    "task.progress",
                    &json!({ "taskId": task_id, "progressNote": bounded }),
                    now,
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            (
                seq,
                json!({ "taskId": task_id, "progressNote": bounded }),
                None,
                task_id,
            )
        }
        "mail.send" => {
            let p: SendMailParams = parse_params(&req.params)?;
            let (msg_id, delivery_ids, seq) = store.send_mail(&principal.subject, &p, now)?;
            (
                seq,
                json!({ "messageId": msg_id, "deliveryIds": delivery_ids }),
                None,
                msg_id,
            )
        }
        "approval.transfer" => {
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let approval_id = req_str(&req.params, "approvalId")?;
            let new_owner = req_str(&req.params, "newOwnerLabel")?;
            let rev = store.transfer_approval_owner(&approval_id, &new_owner, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (
                seq,
                json!({ "approvalId": approval_id, "ownerLabel": new_owner, "ownerRevision": rev }),
                None,
                approval_id,
            )
        }
        "worker.done" => {
            let p: WorkerDoneParams = parse_params(&req.params)?;
            let (receipt, seq) = store.worker_done(&p, now)?;
            (seq, receipt, Some("confirm_stop"), p.dispatch_id)
        }
        "worker.stop" => {
            let task_id = req_str(&req.params, "taskId")?;
            super::authority::verify_actor_controls_task(store, principal, &task_id)?;
            let inspection = if principal.role == PrincipalRole::Human {
                store.stop_inspection_plan(&task_id, &principal.subject, now)?
            } else {
                None
            };
            let cancelled = match inspection {
                Some(ids) => ids,
                None => super::delegate_mcp::cancel_task_with_cascade(store, &task_id, now)?,
            };
            let seq = store.watermark_seq().unwrap_or(0);
            (
                seq,
                json!({
                    "taskId": task_id,
                    "status": "cancel_requested",
                    "cancelledTaskIds": cancelled
                }),
                None,
                task_id,
            )
        }
        "worker.abandon" => {
            let dispatch_id = req_str(&req.params, "dispatchId")?;
            super::authority::verify_actor_controls_dispatch(store, principal, &dispatch_id)?;
            let seq = store.abandon_dispatch(&dispatch_id, now)?;
            (
                seq,
                json!({ "dispatchId": dispatch_id, "state": "fenced" }),
                None,
                dispatch_id,
            )
        }
        "effect.reconcile" => {
            let task = req_str(&req.params, "taskId")?;
            let operation = req_str(&req.params, "operationId")?;
            let confirmed = req.params["confirmed"].as_bool().ok_or_else(|| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidEffect")
            })?;
            let seq = store.reconcile(&task, &operation, confirmed, &principal.channel, now)?;
            (seq, json!({"operationId":operation}), None, task)
        }
        "worker.retry" => {
            let task_id = req_str(&req.params, "taskId")?;
            let seq = store.retry_task(&task_id, now)?;
            (
                seq,
                json!({ "taskId": task_id, "state": "ready" }),
                None,
                task_id,
            )
        }
        "question.ask" => {
            let p: AskQuestionParams = parse_params(&req.params)?;
            let (qid, seq) = store.ask_question(&p, now)?;
            (
                seq,
                json!({ "questionId": qid, "status": "open" }),
                Some("wait_answer"),
                qid,
            )
        }
        "question.answer" => {
            let p: AnswerQuestionParams = parse_params(&req.params)?;
            super::authority::verify_actor_controls_question(
                store,
                principal,
                &p.question_id,
                &p.dispatch_id,
            )?;
            let role_str = match principal.role {
                PrincipalRole::Human => "human",
                PrincipalRole::Coordinator => "coordinator",
                _ => "other",
            };
            let (res, seq) = store.answer_question(role_str, &p, now)?;
            (seq, res, Some("observe_dispatch"), p.question_id)
        }
        "mail.check" => {
            let mailbox_id = req_str(&req.params, "mailboxId")?;
            let lease_ms = req
                .params
                .get("leaseMs")
                .and_then(Value::as_i64)
                .unwrap_or(30_000)
                .clamp(1000, 300_000);
            let deliveries = store.check_mail_for(principal, &mailbox_id, lease_ms, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "deliveries": deliveries }), None, mailbox_id)
        }
        "mail.ack" => {
            let p: AckMailParams = parse_params(&req.params)?;
            let acked = store.ack_mail(&p, now)?;
            super::handoff_release::validate_ack(store, principal, &p, now)?;
            store.complete_consumed_handoff(principal, &p, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (
                seq,
                json!({ "deliveryId": p.delivery_id, "acked": acked }),
                None,
                p.delivery_id,
            )
        }
        "settings.get" => {
            let seq = store.watermark_seq().unwrap_or(0);
            let active = store.active_slot_count()?;
            (
                seq,
                json!({ "maxConcurrentSlots": store.max_concurrent_slots(), "activeSlots": active }),
                None,
                "settings".to_string(),
            )
        }
        "settings.update" => {
            let (seq, result) = slot_settings::update(store, principal, &req.params, host, now)?;
            (seq, result, None, "settings".to_string())
        }
        "approval.decide" => {
            let input: super::approval::ApprovalDecisionInput = parse_params(&req.params)?;
            let (state, seq) = store.decide_approval(principal, &input, now)?;
            (
                seq,
                json!({ "approvalId": input.approval_id, "state": state }),
                None,
                input.approval_id,
            )
        }
        "handoff.omitted" => {
            return super::handoff_rt::review::omitted::read(store, principal, req, host, now);
        }
        "race.create" => race_start
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidRunInput",
                )
            })?
            .execute(store, host.data_dir.as_deref(), now)?,
        "gate.create" => task_gate::execute(
            store,
            principal,
            req,
            &host.instance_id,
            host.vault_epoch,
            now,
        )?,
        "gate.resolve" => task_gate::resolve(
            store,
            principal,
            req,
            &host.instance_id,
            host.vault_epoch,
            now,
        )?,
        "agent.catalog" => {
            let seq = store.watermark_seq().unwrap_or(0);
            let catalog = super::adapters::agent_catalog();
            (
                seq,
                json!({ "agents": catalog }),
                None,
                "catalog".to_string(),
            )
        }
        "platform.probe" => {
            let seq = store.watermark_seq().unwrap_or(0);
            // Active owner checks run outside the writer in host_probe.
            let probe = super::policy::PlatformIsolationProbe::probe_current_host();
            (seq, json!({ "probe": probe }), None, "probe".to_string())
        }
        "usage.billing_import" => {
            store.import_statement(principal, &req.params, host.vault_locked, now)?
        }
        "usage.summary" => {
            let report = store.usage_summary_wire(principal, req, host.vault_locked, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (
                seq,
                serde_json::to_value(report).unwrap_or(Value::Null),
                None,
                "usage".to_string(),
            )
        }
        "usage.pricing_refresh" => super::usage_pricing_cmd::handle_usage_pricing_refresh(
            store, principal, req, now, host,
        )?,
        "events.since" => {
            let generation = req_str(&req.params, "generation")?;
            let after_seq: u64 = req
                .params
                .get("afterSeq")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let mut events = store.events_since(&generation, after_seq, 200)?;
            if !main_owner || host.vault_locked || store.conn.is_readonly("main").unwrap_or(true) {
                store.redact_main_only_events(&mut events)?;
            }
            if principal.audience == "mobile" {
                let owner = principal
                    .device_id
                    .as_deref()
                    .zip(req.params["_deviceEpoch"].as_i64());
                for event in &mut events {
                    if event.event_type.starts_with("mobile.handover.")
                        && !owner.is_some_and(|(device, epoch)| {
                            store.visible_handover(&event.entity_id, device, epoch)
                        })
                    {
                        // Advance the cursor across private events without revealing the receipt.
                        event.event_type = "projection.invalidated".into();
                        event.entity_id.clear();
                        event.run_id = None;
                        event.projection = Value::Null;
                        event.revision = "0".into();
                    }
                }
            }
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "events": events }), None, "events".to_string())
        }
        _ => super::dispatch_ext::dispatch_extended_command(store, principal, req, now, host)?,
    };

    if cache_receipt {
        let sanitized = sanitize_receipt_for_idempotency(&req.command, &result);
        let receipt_to_store = match &domain_binding {
            Some(binding) => super::domain_replay::protect(
                binding,
                req.params["action"].as_str().unwrap_or_default(),
                &sanitized,
            ),
            None => sanitized,
        };
        store.idempotency_commit(
            &format!("{}:{}", principal.channel, principal.subject),
            &req.command,
            &req.request_id,
            &entity_ref,
            &receipt_to_store,
        )?;
    }
    Ok((seq, result, next))
}

/// R4-02: Never persist raw secrets (e.g., External MCP bearer tokens) into `idempotency_keys.receipt_json`.
/// First issuance returns the token once in memory; idempotent retries return non-sensitive metadata only.
fn sanitize_receipt_for_idempotency(command: &str, receipt: &Value) -> Value {
    if command == "handoff.prepare" {
        // Cache only the fact that this request ID was consumed. The preview
        // and its confirmation material stay out of this second durable copy.
        return json!({"reviewRequired":true});
    }
    let mut stored = receipt.clone();
    if let Some(obj) = stored.as_object_mut() {
        let had_secret = command == "mcp.grant_create"
            || obj.contains_key("token")
            || obj.contains_key("secret");
        if had_secret {
            obj.remove("token");
            obj.remove("tokenOnce");
            obj.remove("secret");
            obj.insert("tokenRedacted".into(), json!(true));
        }
    }
    stored
}

pub(super) fn parse_params<T: serde::de::DeserializeOwned>(
    val: &Value,
) -> Result<T, OrchestrationError> {
    serde_json::from_value(val.clone()).map_err(|e| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidParams")
            .with_details(json!({ "reason": e.to_string() }))
    })
}

pub(super) fn req_str(val: &Value, key: &str) -> Result<String, OrchestrationError> {
    val.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.missingField")
                .with_details(json!({ "field": key }))
        })
}
