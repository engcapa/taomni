//! Command dispatch implementation for `OrchestrationService` (§3.2).

use super::contract::{
    AckMailParams, AnswerQuestionParams, AskQuestionParams, AuthenticatedPrincipal,
    CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError, OrchestrationRequest,
    PrincipalRole, WorkerDoneParams,
};
use super::scheduler::IdempotencyCheck;
use super::store::OrchestrationStore;
use serde_json::{Value, json};

pub(super) fn is_read_only_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "run.list"
            | "task.list"
            | "events.since"
            | "settings.get"
            | "agent.catalog"
            | "platform.probe"
    )
}

pub(super) fn dispatch_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    pin: Option<Result<(String, String), OrchestrationError>>,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    let mutating = !is_read_only_command(&req.command);
    if mutating {
        match store.idempotency_check(
            &format!("{}:{}", principal.channel, principal.subject),
            &req.command,
            &req.request_id,
            &req.params,
            now,
        )? {
            IdempotencyCheck::Cached(val) => {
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
        "run.plan" => {
            let input: CreateRunParams = parse_params(&req.params)?;
            let (run_id, task_id, seq) = store.create_plan(&principal.subject, &input, now)?;
            if input.lead_agent == "Taomni Built-in" {
                let (root, oid) = pin.ok_or_else(|| {
                    OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied")
                })??;
                store
                    .conn
                    .execute(
                        "INSERT INTO inspection_pins(run_id,repo_root,base_commit) VALUES (?1,?2,?3)",
                        rusqlite::params![run_id, root, oid],
                    )
                    .map_err(|e| super::scheduler::store_err("pin inspection", e))?;
            }
            (seq, json!({"runId":run_id,"taskId":task_id}), None, run_id)
        }
        "review.annotate" | "review.send" | "review.resolve" | "review.discard" => {
            let (task_id, seq) =
                store.review_command(&req.command, &req.params, &principal.subject, now)?;
            (seq, json!({"taskId":task_id}), None, task_id)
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
            let (task_id, state, seq) = store.create_task(&p, now)?;
            let res = json!({ "taskId": task_id, "state": state });
            (seq, res, Some("claim_or_observe"), task_id)
        }
        "task.list" => {
            let run_id = req.params.get("runId").and_then(Value::as_str);
            let tasks = store.list_tasks_json(run_id)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "tasks": tasks }), None, "tasks".to_string())
        }
        "worker.done" => {
            let p: WorkerDoneParams = parse_params(&req.params)?;
            let (receipt, seq) = store.worker_done(&p, now)?;
            (seq, receipt, Some("confirm_stop"), p.dispatch_id)
        }
        "worker.stop" => {
            let task_id = req_str(&req.params, "taskId")?;
            let seq = store.cancel_task(&task_id, now)?;
            (
                seq,
                json!({ "taskId": task_id, "status": "cancel_requested" }),
                None,
                task_id,
            )
        }
        "worker.abandon" => {
            let dispatch_id = req_str(&req.params, "dispatchId")?;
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
            let deliveries = store.check_mail(&mailbox_id, lease_ms, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "deliveries": deliveries }), None, mailbox_id)
        }
        "mail.ack" => {
            let p: AckMailParams = parse_params(&req.params)?;
            let acked = store.ack_mail(&p, now)?;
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
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let slots = req
                .params
                .get("maxConcurrentSlots")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidSlots",
                    )
                })? as usize;
            let applied = store
                .save_max_concurrent_slots(slots)
                .map_err(|e| super::scheduler::store_err("save slot limit", e))?;
            let seq = store
                .append_event(
                    None,
                    "settings",
                    1,
                    "settings.updated",
                    &json!({"maxConcurrentSlots": applied}),
                    now,
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            (
                seq,
                json!({ "maxConcurrentSlots": applied }),
                None,
                "settings".to_string(),
            )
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
        "gate.resolve" => {
            let gate_id = req_str(&req.params, "gateId")?;
            let expected_version = req
                .params
                .get("revision")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<i64>().ok())
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidRevision",
                    )
                })?;
            let decision = req_str(&req.params, "decision")?;
            let reason = req.params.get("reason").and_then(Value::as_str);
            let seq = store.resolve_gate(
                &gate_id,
                expected_version,
                &decision,
                &principal.subject,
                reason,
                now,
            )?;
            (
                seq,
                json!({ "gateId": gate_id, "decision": decision }),
                None,
                gate_id,
            )
        }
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
            let probe = super::policy::PlatformIsolationProbe::probe_current_host();
            (seq, json!({ "probe": probe }), None, "probe".to_string())
        }
        "events.since" => {
            let generation = req_str(&req.params, "generation")?;
            let after_seq: u64 = req
                .params
                .get("afterSeq")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let events = store.events_since(&generation, after_seq, 200)?;
            let seq = store.watermark_seq().unwrap_or(0);
            (seq, json!({ "events": events }), None, "events".to_string())
        }
        _ => {
            return Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.unknownCommand",
            ));
        }
    };

    if mutating {
        store.idempotency_commit(
            &format!("{}:{}", principal.channel, principal.subject),
            &req.command,
            &req.request_id,
            &entity_ref,
            &result,
        )?;
    }
    Ok((seq, result, next))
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
