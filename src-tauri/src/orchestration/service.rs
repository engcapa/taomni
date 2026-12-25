//! OrchestrationService, OS-level single-writer lock, and OrchestrationClient (§2.1, §2.2, §3.2).

use super::contract::{
    AckMailParams, AnswerQuestionParams, AskQuestionParams, AuthenticatedPrincipal,
    CreateRunParams, CreateTaskParams, ErrorCode, HandshakeRequest, HandshakeResponse,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationError, OrchestrationEvent, OrchestrationRequest,
    OrchestrationResponse, PrincipalRole, SubscriptionSnapshot, WorkerDoneParams,
};
use super::scheduler::IdempotencyCheck;
use super::store::{OrchestrationStore, now_ms};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use uuid::Uuid;

fn try_lock_exclusive(file: &File) -> bool {
    file.try_lock().is_ok()
}

pub struct WriterLease {
    _file: File,
    path: PathBuf,
}

impl WriterLease {
    pub fn try_acquire(data_dir: &Path) -> Result<Self, OrchestrationError> {
        std::fs::create_dir_all(data_dir).map_err(|e| {
            OrchestrationError::new(ErrorCode::RuntimeUnavailable, true, "orch.error.dataDir")
                .with_details(json!({ "reason": e.to_string() }))
        })?;
        let path = data_dir.join("orchestration.writer.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    true,
                    "orch.error.writerLock",
                )
                .with_details(json!({ "reason": e.to_string() }))
            })?;
        if !try_lock_exclusive(&file) {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writerBusy",
            ));
        }
        Ok(Self { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, Clone)]
pub struct SubscriptionHandle {
    pub subscription_id: String,
    pub window_label: String,
    pub generation: String,
}

pub struct OrchestrationService {
    pub(crate) leases: super::ipc::ProxyLeaseRegistry,
    store: Mutex<OrchestrationStore>,
    instance_id: String,
    generation: String,
    data_dir: Option<PathBuf>,
    _writer_lease: Option<WriterLease>,
    frozen: AtomicBool,
    events_tx: broadcast::Sender<OrchestrationEvent>,
    subscriptions: Mutex<HashMap<String, SubscriptionHandle>>,
}

impl OrchestrationService {
    pub fn open_persistent(data_dir: &Path, generation: impl Into<String>) -> Result<Self, String> {
        let generation = generation.into();
        let lease = WriterLease::try_acquire(data_dir).map_err(|e| e.message_key)?;
        let db_path = data_dir.join("orchestration.db");
        let store = OrchestrationStore::open(&db_path, generation.clone())?;
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            leases: Default::default(),
            store: Mutex::new(store),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: Some(lease),
            frozen: AtomicBool::new(false),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    pub fn open_in_memory(generation: impl Into<String>) -> Result<Self, String> {
        let generation = generation.into();
        let store = OrchestrationStore::open_in_memory(generation.clone())?;
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            leases: Default::default(),
            store: Mutex::new(store),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: None,
            _writer_lease: None,
            frozen: AtomicBool::new(false),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    pub(crate) fn store_guard(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, OrchestrationStore>, OrchestrationError> {
        self.store.lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storePoisoned")
        })
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::Acquire)
    }

    /// Stop admitting new dispatches and clear subscriptions during graceful shutdown (§2.2).
    pub fn shutdown(&self) {
        self.frozen.store(true, Ordering::Release);
        if let Ok(mut subs) = self.subscriptions.lock() {
            subs.clear();
        }
    }

    pub fn handshake(
        &self,
        req: &HandshakeRequest,
    ) -> Result<HandshakeResponse, OrchestrationError> {
        if req.protocol != ORCHESTRATION_PROTOCOL_V1 {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.protocolMismatch",
            )
            .with_details(json!({ "supported": ORCHESTRATION_PROTOCOL_V1 })));
        }
        if req.generation != self.generation || req.instance_id != self.instance_id {
            return Err(OrchestrationError::new(
                ErrorCode::ProfileChanged,
                false,
                "orch.error.profileChanged",
            ));
        }
        Ok(HandshakeResponse {
            ok: true,
            protocol: ORCHESTRATION_PROTOCOL_V1.to_string(),
            generation: self.generation.clone(),
            instance_id: self.instance_id.clone(),
            capabilities: vec![
                "runs".into(),
                "tasks".into(),
                "questions".into(),
                "mailbox".into(),
                "approvals".into(),
                "plan-review".into(),
            ],
            writer_role: "primary".to_string(),
        })
    }

    pub fn subscribe(
        &self,
        window_label: impl Into<String>,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        if self.is_frozen() {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.runtimeUnavailable",
            ));
        }
        let sub_id = format!("sub-{}", Uuid::new_v4().simple());
        let label = window_label.into();
        let store = self.store.lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storePoisoned")
        })?;
        let mut snapshot = store.build_snapshot(sub_id.clone())?;
        snapshot.window_label = label.clone();
        if let Ok(mut subs) = self.subscriptions.lock() {
            subs.insert(
                sub_id.clone(),
                SubscriptionHandle {
                    subscription_id: sub_id,
                    window_label: label,
                    generation: self.generation.clone(),
                },
            );
        }
        Ok(snapshot)
    }

    pub fn unsubscribe_window(&self, id: &str, window: &str) -> bool {
        let Ok(mut subs) = self.subscriptions.lock() else {
            return false;
        };
        if subs.get(id).is_some_and(|s| s.window_label == window) {
            subs.remove(id);
            true
        } else {
            false
        }
    }

    pub fn unsubscribe(&self, subscription_id: &str) -> bool {
        self.subscriptions
            .lock()
            .map(|mut subs| subs.remove(subscription_id).is_some())
            .unwrap_or(false)
    }

    pub fn event_receiver(&self) -> broadcast::Receiver<OrchestrationEvent> {
        self.events_tx.subscribe()
    }

    pub fn execute(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
    ) -> OrchestrationResponse {
        if !request.params.is_object()
            || request.request_id.trim().is_empty()
            || request.request_id.chars().count() > 256
        {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidRequest",
                ),
                None,
            );
        }
        if request.protocol != ORCHESTRATION_PROTOCOL_V1 {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.protocolMismatch",
                ),
                None,
            );
        }
        if self.is_frozen() && !is_read_only_command(&request.command) {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.runtimeShuttingDown",
                ),
                None,
            );
        }
        // Reject self-asserted authority fields in params (§3.2).
        if let Some(obj) = request.params.as_object() {
            for forbidden in ["from", "role", "personOnly", "answerer"] {
                if obj.contains_key(forbidden) {
                    return OrchestrationResponse::failure(
                        request.request_id,
                        OrchestrationError::new(
                            ErrorCode::Unauthorized,
                            false,
                            "orch.error.selfAssertedAuthority",
                        ),
                        None,
                    );
                }
            }
        }
        #[cfg(target_os = "linux")]
        if request.command == "local.inspect"
            && principal.role == PrincipalRole::Human
            && principal.channel == "desktop:main"
        {
            return match req_str(&request.params, "runId").and_then(|run| self.inspect(&run)) {
                Ok(seq) => OrchestrationResponse::success(
                    request.request_id,
                    seq,
                    json!({"inspected":true}),
                    None,
                ),
                Err(error) => OrchestrationResponse::failure(request.request_id, error, None),
            };
        }
        // Resolve Git outside the SQLite writer. Only a main-window user may
        // request local reads. A cached run remains replayable if the repo moved.
        #[cfg(target_os = "linux")]
        let pin = (request.command == "run.plan"
            && request.params["leadAgent"] == "Taomni Built-in"
            && principal.role == PrincipalRole::Human
            && principal.channel == "desktop:main")
            .then(|| self.prepare_inspection(&request.params));
        #[cfg(not(target_os = "linux"))]
        let pin = None;
        let now = now_ms();
        let result = self.commit(|store| {
            super::admission::authorize(store, principal, &request)?;
            dispatch_command(store, principal, &request, now, pin)
        });
        match result {
            Ok((seq, result, next)) => {
                OrchestrationResponse::success(request.request_id, seq, result, next)
            }
            Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
        }
    }

    /// Publish the stored projections, in commit order, while still holding the writer.
    pub(crate) fn commit<T>(
        &self,
        write: impl FnOnce(&mut OrchestrationStore) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let mut store = self.store_guard()?;
        let (value, events) = store.atomic(|store| {
            let before = store
                .watermark_seq()
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            let value = write(store)?;
            let events = store.events_since(store.generation(), before, 500)?;
            Ok((value, events))
        })?;
        for event in events {
            let _ = self.events_tx.send(event);
        }
        Ok(value)
    }

    pub fn with_store<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut OrchestrationStore) -> Result<R, String>,
    {
        let mut guard = self
            .store
            .lock()
            .map_err(|_| "orchestration store poisoned".to_string())?;
        f(&mut guard)
    }
}

/// Thin client held by `CoreState` — never holds a strong reference back to `AppState` (§2.1).
#[derive(Clone)]
pub struct OrchestrationClient {
    #[cfg(target_os = "linux")]
    listener: Option<Arc<super::listener::Listener>>,
    service: Arc<OrchestrationService>,
}

impl OrchestrationClient {
    pub fn new(service: Arc<OrchestrationService>) -> Self {
        #[cfg(target_os = "linux")]
        let listener = service.data_dir().and_then(|_| {
            super::listener::Listener::start(&service)
                .map(Arc::new)
                .map_err(|_| eprintln!("Fleet CLI listener unavailable"))
                .ok()
        });
        Self {
            service,
            #[cfg(target_os = "linux")]
            listener,
        }
    }

    pub fn service(&self) -> &Arc<OrchestrationService> {
        &self.service
    }

    pub fn execute(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
    ) -> OrchestrationResponse {
        self.service.execute(principal, request)
    }

    pub fn subscribe(
        &self,
        window_label: impl Into<String>,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        self.service.subscribe(window_label)
    }

    pub fn unsubscribe(&self, subscription_id: &str) -> bool {
        self.service.unsubscribe(subscription_id)
    }

    pub fn shutdown(&self) {
        self.service.shutdown();
        #[cfg(target_os = "linux")]
        if let Some(listener) = &self.listener {
            listener.stop();
        }
    }
}

fn is_read_only_command(cmd: &str) -> bool {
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

fn dispatch_command(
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
                store.conn.execute("INSERT INTO inspection_pins(run_id,repo_root,base_commit) VALUES (?1,?2,?3)",
                    rusqlite::params![run_id,root,oid])
                    .map_err(|e|super::scheduler::store_err("pin inspection",e))?;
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

fn parse_params<T: serde::de::DeserializeOwned>(val: &Value) -> Result<T, OrchestrationError> {
    serde_json::from_value(val.clone()).map_err(|e| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidParams")
            .with_details(json!({ "reason": e.to_string() }))
    })
}

fn req_str(val: &Value, key: &str) -> Result<String, OrchestrationError> {
    val.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.missingField")
                .with_details(json!({ "field": key }))
        })
}
