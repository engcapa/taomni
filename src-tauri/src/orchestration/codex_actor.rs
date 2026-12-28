//! Windowless Codex `app-server --listen stdio://` bidirectional JSON-RPC actor (§5.1 / TASK-09b).
//!
//! Uses 3-way RPC framing (`classify_codex_rpc_frame`) so server requests (with either string
//! or numeric JSON-RPC `id`) are NEVER dropped, replies on the exact original request ID,
//! refuses to silently start a fresh thread when `thread/resume` fails, and terminates the
//! process group with OS exit proof on `stop()`.

use super::actor_io::{
    LineRead, MAX_STDOUT_LINE_BYTES, PendingPermission, PermissionDecision, PermissionKey,
    ProcessExitProof, prepare_windowless_command, read_bounded_line, spawn_bounded_stderr_drain,
};
use super::actor_process::ActorProcess;
use super::adapters::{
    AdapterEvent, AdapterEventEnvelope, CodexRpcFrame, LivenessState, ResumeOutcome,
    classify_codex_rpc_frame,
};
use super::contract::{ErrorCode, OrchestrationError};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};

#[derive(Debug, Clone)]
pub struct CodexLaunchPlan {
    pub binary: String,
    pub worktree_cwd: PathBuf,
    pub attempt_epoch: u64,
    pub context_generation: u64,
    pub resume_thread_id: Option<String>,
    pub model: Option<String>,
    pub approval_policy: String,
    pub sandbox: String,
    pub proxy_url: Option<String>,
    pub extra_args: Vec<String>,
    pub extra_env: Vec<(String, String)>,
}

struct OutboundFrame {
    payload: String,
    written: Option<oneshot::Sender<()>>,
}

impl OutboundFrame {
    fn new(payload: String) -> Self {
        Self {
            payload,
            written: None,
        }
    }

    async fn write(self, pipe: &mut (impl tokio::io::AsyncWrite + Unpin)) -> std::io::Result<()> {
        let send = async {
            pipe.write_all(self.payload.as_bytes()).await?;
            pipe.write_all(b"\n").await?;
            pipe.flush().await
        };
        if let Some(mut ack) = self.written {
            // Losing the waiter may leave a partial frame. Stop this writer and
            // let the supervisor fence the actor, never retry on this stream.
            tokio::select! {
                biased;
                _ = ack.closed() => return Err(std::io::ErrorKind::Interrupted.into()),
                result = send => result?,
            }
            ack.send(()).map_err(|_| std::io::ErrorKind::Interrupted)?;
        } else {
            send.await?;
        }
        Ok(())
    }
}

async fn write_decision(
    tx: &mpsc::UnboundedSender<OutboundFrame>,
    payload: String,
) -> Result<(), OrchestrationError> {
    let closed = || {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.codexWriterClosed",
        )
    };
    let (written, receipt) = oneshot::channel();
    tx.send(OutboundFrame {
        payload,
        written: Some(written),
    })
    .map_err(|_| closed())?;
    receipt.await.map_err(|_| closed())
}

struct SharedCodex {
    thread_id: Option<String>,
    active_turn_id: Option<String>,
    pending_rpc: HashMap<u64, (String, oneshot::Sender<Result<Value, String>>)>,
    pending_permissions: HashMap<PermissionKey, PendingPermission>,
    liveness: LivenessState,
    exit_code: Option<i32>,
    source_seq: u64,
}

impl SharedCodex {
    fn next_seq(&mut self) -> u64 {
        self.source_seq += 1;
        self.source_seq
    }
}

pub struct CodexActor {
    attempt_epoch: u64,
    context_generation: u64,
    model: Option<String>,
    child: Arc<Mutex<ActorProcess>>,
    control_tx: mpsc::UnboundedSender<OutboundFrame>,
    request_tx: mpsc::UnboundedSender<OutboundFrame>,
    events_tx: broadcast::Sender<AdapterEventEnvelope>,
    shared: Arc<StdMutex<SharedCodex>>,
    stderr_tail: Arc<StdMutex<String>>,
    stopped: Arc<AtomicBool>,
    next_id: AtomicU64,
    reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    writer_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl CodexActor {
    pub async fn spawn(plan: CodexLaunchPlan) -> Result<Self, OrchestrationError> {
        let mut args = if plan.extra_args.is_empty() {
            vec!["app-server".into(), "--listen".into(), "stdio://".into()]
        } else {
            plan.extra_args.clone()
        };
        let mut cmd = prepare_windowless_command(
            &plan.binary,
            &args,
            &plan.worktree_cwd,
            plan.proxy_url.as_deref(),
            &plan.extra_env,
        )?;
        let _ = &mut args;
        let mut child = ActorProcess::spawn(&mut cmd, &plan.extra_env).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.codexSpawnFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.codexNoStdin",
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.codexNoStdout",
            )
        })?;
        let stderr_tail = Arc::new(StdMutex::new(String::new()));
        if let Some(stderr_pipe) = child.stderr.take() {
            spawn_bounded_stderr_drain(stderr_pipe, stderr_tail.clone());
        }

        let (control_tx, mut control_rx) = mpsc::unbounded_channel::<OutboundFrame>();
        let (request_tx, mut request_rx) = mpsc::unbounded_channel::<OutboundFrame>();
        let (events_tx, _) = broadcast::channel::<AdapterEventEnvelope>(256);
        let shared = Arc::new(StdMutex::new(SharedCodex {
            thread_id: None,
            active_turn_id: None,
            pending_rpc: HashMap::new(),
            pending_permissions: HashMap::new(),
            liveness: LivenessState::Live,
            exit_code: None,
            source_seq: 0,
        }));
        let stopped = Arc::new(AtomicBool::new(false));

        let w_stopped = stopped.clone();
        let writer_task = tokio::spawn(async move {
            let mut stdin = stdin;
            loop {
                let frame = tokio::select! {
                    biased;
                    c = control_rx.recv() => match c { Some(f) => f, None => break },
                    r = request_rx.recv() => match r { Some(f) => f, None => break },
                };
                if w_stopped.load(Ordering::Acquire) {
                    break;
                }
                if frame.write(&mut stdin).await.is_err() {
                    break;
                }
            }
            let _ = stdin.shutdown().await;
        });

        let r_shared = shared.clone();
        let r_events = events_tx.clone();
        let r_ctrl = control_tx.clone();
        let r_stopped = stopped.clone();
        let epoch = plan.attempt_epoch;
        let gen_id = plan.context_generation;
        let reader_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match read_bounded_line(&mut reader, &mut buf, MAX_STDOUT_LINE_BYTES).await {
                    Ok(LineRead::Eof) => break,
                    Ok(LineRead::Truncated) | Err(_) => {
                        emit_codex(
                            &r_shared,
                            &r_events,
                            epoch,
                            gen_id,
                            AdapterEvent::Disconnected {
                                reason: "codex_stdout_error".into(),
                            },
                        );
                        break;
                    }
                    Ok(LineRead::Line) => {
                        let line = String::from_utf8_lossy(&buf);
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                            continue;
                        };
                        let Ok(frame) = classify_codex_rpc_frame(&val) else {
                            continue;
                        };
                        match frame {
                            CodexRpcFrame::Response { id, result, error } => {
                                if let Some(num_id) = id.as_u64() {
                                    let pending = r_shared
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .pending_rpc
                                        .remove(&num_id);
                                    if let Some((method, tx)) = pending {
                                        if error.is_none() {
                                            if let Some(ref value) = result {
                                                let mut st = r_shared
                                                    .lock()
                                                    .unwrap_or_else(|e| e.into_inner());
                                                if matches!(
                                                    method.as_str(),
                                                    "thread/start" | "thread/resume"
                                                ) {
                                                    if let Some(thread) = value
                                                        .pointer("/thread/id")
                                                        .and_then(Value::as_str)
                                                        .filter(|s| !s.is_empty())
                                                    {
                                                        st.thread_id = Some(thread.to_string());
                                                    }
                                                } else if method == "turn/start" {
                                                    if let Some(turn) = value
                                                        .pointer("/turn/id")
                                                        .or_else(|| value.get("turnId"))
                                                        .and_then(Value::as_str)
                                                        .filter(|s| !s.is_empty())
                                                    {
                                                        st.active_turn_id = Some(turn.to_owned());
                                                        let env = AdapterEventEnvelope {
                                                            attempt_epoch: epoch,
                                                            context_generation: gen_id,
                                                            session_ref: st
                                                                .thread_id
                                                                .clone()
                                                                .unwrap_or_default(),
                                                            turn_ref: Some(turn.to_owned()),
                                                            source_seq: st.next_seq(),
                                                            event: AdapterEvent::PromptAccepted {
                                                                turn_id: turn.to_owned(),
                                                            },
                                                        };
                                                        let _ = r_events.send(env);
                                                    }
                                                }
                                            }
                                        }
                                        let res = if let Some(err) = error {
                                            Err(err.to_string())
                                        } else {
                                            Ok(result.unwrap_or(Value::Null))
                                        };
                                        let _ = tx.send(res);
                                    }
                                }
                            }
                            CodexRpcFrame::ServerRequest { id, method, params } => {
                                if matches!(
                                    method.as_str(),
                                    "item/commandExecution/requestApproval"
                                        | "item/fileChange/requestApproval"
                                ) {
                                    let id_str = id
                                        .as_str()
                                        .map(ToOwned::to_owned)
                                        .unwrap_or_else(|| id.to_string());
                                    let tool_call_id = params
                                        .get("itemId")
                                        .or_else(|| params.get("callId"))
                                        .and_then(Value::as_str)
                                        .map(ToOwned::to_owned);
                                    {
                                        let mut st =
                                            r_shared.lock().unwrap_or_else(|e| e.into_inner());
                                        // Native approvals are valid only for this thread and
                                        // active turn, and only the two known response contracts.
                                        if st.thread_id.as_deref().is_none_or(|thread| {
                                            params["threadId"].as_str() != Some(thread)
                                        }) || st.active_turn_id.as_deref().is_none_or(|turn| {
                                            params["turnId"].as_str() != Some(turn)
                                        }) || tool_call_id.as_deref().is_none_or(str::is_empty)
                                            || st
                                                .pending_permissions
                                                .values()
                                                .any(|pending| pending.raw_request_id == id)
                                        {
                                            let payload = json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"unbound or duplicate approval request"}}).to_string();
                                            let _ = r_ctrl.send(OutboundFrame::new(payload));
                                            continue;
                                        }
                                        let key = PermissionKey {
                                            actor_generation: gen_id,
                                            provider_request_id: id_str,
                                            session_ref: st.thread_id.clone().unwrap_or_default(),
                                            turn_ref: st.active_turn_id.clone(),
                                            tool_call_id,
                                        };
                                        st.pending_permissions.insert(
                                            key.clone(),
                                            PendingPermission {
                                                key,
                                                raw_request_id: id.clone(),
                                                tool_name: method.clone(),
                                                tool_input: params,
                                            },
                                        );
                                    }
                                    emit_codex(
                                        &r_shared,
                                        &r_events,
                                        epoch,
                                        gen_id,
                                        AdapterEvent::RequiresAction {
                                            request_id: id,
                                            tool_name: method,
                                            offered_options: vec![
                                                "accept".into(),
                                                "decline".into(),
                                            ],
                                        },
                                    );
                                } else {
                                    // Unknown server request: reply JSON-RPC -32601 on original ID.
                                    let err_frame = json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "error": { "code": -32601, "message": format!("unsupported method {method}") }
                                    })
                                    .to_string();
                                    let _ = r_ctrl.send(OutboundFrame::new(err_frame));
                                }
                            }
                            CodexRpcFrame::Notification { method, params } => {
                                handle_codex_notification(
                                    &method, &params, &r_shared, &r_events, epoch, gen_id,
                                );
                            }
                        }
                    }
                }
            }
            let unfinished = {
                let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                for (_, (_, tx)) in st.pending_rpc.drain() {
                    let _ = tx.send(Err("codex stdout closed".into()));
                }
                st.pending_permissions.clear();
                let u = st.active_turn_id.take().is_some();
                if u && !r_stopped.load(Ordering::Acquire) {
                    st.liveness = LivenessState::Unverifiable;
                }
                u
            };
            if !r_stopped.load(Ordering::Acquire) {
                if unfinished {
                    emit_codex(
                        &r_shared,
                        &r_events,
                        epoch,
                        gen_id,
                        AdapterEvent::Disconnected {
                            reason: "codex_eof_before_completed".into(),
                        },
                    );
                } else {
                    // R4-08: Notify supervisor when resident Codex process later exits!
                    emit_codex(
                        &r_shared,
                        &r_events,
                        epoch,
                        gen_id,
                        AdapterEvent::ProcessExited { code: None },
                    );
                }
            }
        });

        let actor = Self {
            attempt_epoch: plan.attempt_epoch,
            context_generation: plan.context_generation,
            model: plan.model.clone(),
            child: Arc::new(Mutex::new(child)),
            control_tx,
            request_tx,
            events_tx,
            shared,
            stderr_tail,
            stopped,
            next_id: AtomicU64::new(1),
            reader_task: Mutex::new(Some(reader_task)),
            writer_task: Mutex::new(Some(writer_task)),
        };
        if let Err(error) = actor.initialize().await {
            use super::provider_guard::FreshHome;
            FreshHome::after_failed_start(
                FreshHome::from_env(&plan.extra_env).as_ref(),
                actor.stop().await,
            );
            return Err(error);
        }
        Ok(actor)
    }

    async fn send_rpc(&self, method: &str, params: Value) -> Result<Value, OrchestrationError> {
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let (tx, rx) = oneshot::channel();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_rpc
            .insert(id, (method.to_owned(), tx));
        let payload =
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        super::launch_admission::enqueue(method, || {
            self.request_tx
                .send(OutboundFrame::new(payload))
                .map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.codexWriterClosed",
                    )
                })
        })?;
        let response = tokio::time::timeout(Duration::from_secs(15), rx).await;
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_rpc
            .remove(&id);
        match response {
            Ok(Ok(Ok(val))) => Ok(val),
            Ok(Ok(Err(msg))) => {
                Err(
                    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.codexRpcError")
                        .with_details(json!({ "reason": msg })),
                )
            }
            _ => Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.codexRpcTimeout",
            )),
        }
    }

    async fn initialize(&self) -> Result<(), OrchestrationError> {
        let res = self
            .send_rpc(
                "initialize",
                json!({
                    "clientInfo": { "name": "taomni-orch", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "experimentalApi": true }
                }),
            )
            .await?;
        let _ = self.control_tx.send(OutboundFrame {
            written: None,
            payload: json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }).to_string(),
        });
        let ver = res
            .get("userAgent")
            .and_then(Value::as_str)
            .unwrap_or("codex-app-server")
            .to_string();
        emit_codex(
            &self.shared,
            &self.events_tx,
            self.attempt_epoch,
            self.context_generation,
            AdapterEvent::Initialized {
                provider: "codex".into(),
                version: ver,
            },
        );
        Ok(())
    }

    /// Start a new thread OR explicitly resume an existing thread.
    /// NEVER silently falls back to `thread/start` on `thread/resume` failure (§5.1).
    pub async fn start_or_resume_thread(
        &self,
        resume_thread_id: Option<&str>,
        cwd: &str,
        approval_policy: &str,
        sandbox: &str,
    ) -> Result<(String, ResumeOutcome), OrchestrationError> {
        if let Some(resume) = resume_thread_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut params = json!({
                "threadId": resume,
                "cwd": cwd,
                "approvalPolicy": approval_policy,
                "sandbox": sandbox
            });
            if let Some(ref m) = self.model {
                params["model"] = json!(m);
            }
            let res = self.send_rpc("thread/resume", params).await;
            return match res {
                Ok(val) => {
                    let tid = val
                        .pointer("/thread/id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if tid != resume {
                        return Ok((String::new(), ResumeOutcome::ContextMissing));
                    }
                    self.shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .thread_id = Some(tid.clone());
                    Ok((tid, ResumeOutcome::Resumed))
                }
                Err(_) => Ok((String::new(), ResumeOutcome::ContextMissing)),
            };
        }
        let mut start_params = json!({
            "cwd": cwd,
            "approvalPolicy": approval_policy,
            "sandbox": sandbox
        });
        if let Some(ref m) = self.model {
            start_params["model"] = json!(m);
        }
        let val = self.send_rpc("thread/start", start_params).await?;
        let tid = val
            .pointer("/thread/id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.codexMissingThreadId",
                )
            })?
            .to_string();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .thread_id = Some(tid.clone());
        Ok((tid, ResumeOutcome::Resumed))
    }

    pub async fn start_turn(&self, text: &str) -> Result<String, OrchestrationError> {
        let thread_id = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.active_turn_id.is_some()
                || st
                    .pending_rpc
                    .values()
                    .any(|(method, _)| method == "turn/start")
            {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.turnAlreadyActive",
                ));
            }
            st.thread_id.clone().ok_or_else(|| {
                OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.codexNoThread")
            })?
        };
        let res = self
            .send_rpc(
                "turn/start",
                json!({
                    "threadId": thread_id,
                    "input": [{ "type": "text", "text": text }]
                }),
            )
            .await?;
        let turn_id = res
            .pointer("/turn/id")
            .or_else(|| res.get("turnId"))
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::EffectUnknown,
                    false,
                    "orch.error.codexMissingTurnId",
                )
            })?
            .to_string();
        Ok(turn_id)
    }

    /// Answer a pending Codex server approval request using its EXACT original string or numeric ID (§5.1).
    pub async fn answer_permission(
        &self,
        key: &PermissionKey,
        decision: PermissionDecision,
    ) -> Result<(), OrchestrationError> {
        if key.actor_generation != self.context_generation {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleActorGeneration",
            ));
        }
        let pending = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_permissions
            .remove(key)
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.permissionNotPending",
                )
            })?;
        let dec = match decision {
            PermissionDecision::AllowOnce { .. } => "accept",
            PermissionDecision::DenyOnce { .. } => "decline",
        };
        let payload = json!({
            "jsonrpc": "2.0",
            "id": pending.raw_request_id,
            "result": { "decision": dec }
        })
        .to_string();
        write_decision(&self.control_tx, payload).await
    }

    pub async fn interrupt_turn(&self) -> Result<(), OrchestrationError> {
        let (tid, turn) = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (st.thread_id.clone(), st.active_turn_id.clone())
        };
        if let (Some(t), Some(u)) = (tid, turn) {
            let _ = self
                .send_rpc("turn/interrupt", json!({ "threadId": t, "turnId": u }))
                .await;
        }
        Ok(())
    }

    pub fn pending_permissions(&self) -> Vec<PendingPermission> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_permissions
            .values()
            .cloned()
            .collect()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AdapterEventEnvelope> {
        self.events_tx.subscribe()
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub async fn stop(&self) -> ProcessExitProof {
        self.stopped.store(true, Ordering::Release);
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.pending_permissions.clear();
            st.active_turn_id = None;
        }
        let _ = self.control_tx.send(OutboundFrame {
            written: None,
            payload: String::new(),
        });
        if let Some(mut h) = self.writer_task.lock().await.take() {
            if tokio::time::timeout(Duration::from_millis(400), &mut h)
                .await
                .is_err()
            {
                h.abort();
                let _ = h.await;
            }
        }
        let proof = self.child.lock().await.stop().await;
        if let Some(h) = self.reader_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), h).await;
        }
        proof
    }
}

impl Drop for CodexActor {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut child) = self.child.try_lock() {
            child.terminate_now();
        }
    }
}

fn emit_codex(
    shared: &Arc<StdMutex<SharedCodex>>,
    tx: &broadcast::Sender<AdapterEventEnvelope>,
    attempt_epoch: u64,
    context_generation: u64,
    event: AdapterEvent,
) {
    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    let env = {
        let seq = st.next_seq();
        AdapterEventEnvelope {
            attempt_epoch,
            context_generation,
            session_ref: st.thread_id.clone().unwrap_or_default(),
            turn_ref: st.active_turn_id.clone(),
            source_seq: seq,
            event,
        }
    };
    let _ = tx.send(env);
}

#[path = "codex_notifications.rs"]
mod notifications;
use notifications::handle_codex_notification;

#[cfg(all(test, target_os = "linux"))]
#[path = "codex_actor_tests.rs"]
mod tests;
