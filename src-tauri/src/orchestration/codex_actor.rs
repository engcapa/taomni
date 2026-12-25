//! Windowless Codex `app-server --stdio` bidirectional JSON-RPC actor (§5.1 / TASK-09b).
//!
//! Uses 3-way RPC framing (`classify_codex_rpc_frame`) so server requests (with either string
//! or numeric JSON-RPC `id`) are NEVER dropped, replies on the exact original request ID,
//! refuses to silently start a fresh thread when `thread/resume` fails, and terminates the
//! process group with OS exit proof on `stop()`.

use super::actor_io::{
    DEFAULT_STOP_GRACE_MS, LineRead, MAX_STDOUT_LINE_BYTES, PendingPermission, PermissionDecision,
    PermissionKey, ProcessExitProof, configure_windowless_command, read_bounded_line,
    spawn_bounded_stderr_drain, terminate_process_group,
};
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
use tokio::process::Child;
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
}

struct SharedCodex {
    thread_id: Option<String>,
    active_turn_id: Option<String>,
    pending_rpc: HashMap<u64, oneshot::Sender<Result<Value, String>>>,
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
    pid: Option<u32>,
    child: Arc<Mutex<Option<Child>>>,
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
            vec!["app-server".to_string(), "--stdio".to_string()]
        } else {
            plan.extra_args.clone()
        };
        let mut cmd = configure_windowless_command(
            &plan.binary,
            &args,
            &plan.worktree_cwd,
            plan.proxy_url.as_deref(),
            &plan.extra_env,
        )?;
        let _ = &mut args;
        let mut child = cmd.spawn().map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.codexSpawnFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let pid = child.id();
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
                if stdin.write_all(frame.payload.as_bytes()).await.is_err()
                    || stdin.write_all(b"\n").await.is_err()
                    || stdin.flush().await.is_err()
                {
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
                                    let tx = {
                                        let mut st =
                                            r_shared.lock().unwrap_or_else(|e| e.into_inner());
                                        // R4-09: Update thread_id & active_turn_id synchronously BEFORE reading the
                                        // next stdout notification line so `thread/tokenUsage/updated` and
                                        // `turn/completed` ALWAYS carry authoritative session_ref & turn_ref!
                                        if error.is_none() {
                                            if let Some(ref val) = result {
                                                if let Some(tid) = val
                                                    .pointer("/thread/id")
                                                    .and_then(Value::as_str)
                                                {
                                                    if !tid.is_empty() {
                                                        st.thread_id = Some(tid.to_string());
                                                    }
                                                }
                                                if let Some(turn_id) = val
                                                    .pointer("/turn/id")
                                                    .or_else(|| val.get("turnId"))
                                                    .and_then(Value::as_str)
                                                {
                                                    if !turn_id.is_empty() {
                                                        st.active_turn_id =
                                                            Some(turn_id.to_string());
                                                    }
                                                }
                                            }
                                        }
                                        st.pending_rpc.remove(&num_id)
                                    };
                                    if let Some(tx) = tx {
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
                                if method.contains("requestApproval") {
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
                                    let _ = r_ctrl.send(OutboundFrame { payload: err_frame });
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
                for (_, tx) in st.pending_rpc.drain() {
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
            pid,
            child: Arc::new(Mutex::new(Some(child))),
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
        actor.initialize().await?;
        Ok(actor)
    }

    async fn send_rpc(&self, method: &str, params: Value) -> Result<Value, OrchestrationError> {
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let (tx, rx) = oneshot::channel();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_rpc
            .insert(id, tx);
        let payload =
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        self.request_tx
            .send(OutboundFrame { payload })
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.codexWriterClosed",
                )
            })?;
        match tokio::time::timeout(Duration::from_secs(15), rx).await {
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
        let thread_id = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .thread_id
            .clone()
            .ok_or_else(|| {
                OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.codexNoThread")
            })?;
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
            .unwrap_or("turn-codex")
            .to_string();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_turn_id = Some(turn_id.clone());
        emit_codex(
            &self.shared,
            &self.events_tx,
            self.attempt_epoch,
            self.context_generation,
            AdapterEvent::PromptAccepted {
                turn_id: turn_id.clone(),
            },
        );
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
        self.control_tx
            .send(OutboundFrame { payload })
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.codexWriterClosed",
                )
            })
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
            payload: String::new(),
        });
        if let Some(h) = self.writer_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_millis(400), h).await;
        }
        let mut exit_code = None;
        let mut confirmed = false;
        let mut guard = self.child.lock().await;
        if let Some(mut c) = guard.take() {
            match tokio::time::timeout(Duration::from_millis(DEFAULT_STOP_GRACE_MS), c.wait()).await
            {
                Ok(Ok(s)) => {
                    exit_code = s.code();
                    confirmed = true;
                }
                _ => {
                    terminate_process_group(c.id());
                    let _ = c.kill().await;
                    if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(2), c.wait()).await
                    {
                        exit_code = s.code();
                        confirmed = true;
                    }
                }
            }
        } else {
            confirmed = true;
        }
        drop(guard);
        if let Some(h) = self.reader_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), h).await;
        }
        ProcessExitProof {
            pid: self.pid,
            exit_code,
            confirmed_exited: confirmed,
            liveness: if confirmed {
                LivenessState::ExitedReclaimed
            } else {
                LivenessState::Unverifiable
            },
        }
    }
}

impl Drop for CodexActor {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child.try_lock() {
            if let Some(mut c) = guard.take() {
                terminate_process_group(c.id());
                let _ = c.start_kill();
            }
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
    let env = {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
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

fn handle_codex_notification(
    method: &str,
    params: &Value,
    shared: &Arc<StdMutex<SharedCodex>>,
    events_tx: &broadcast::Sender<AdapterEventEnvelope>,
    epoch: u64,
    gen_id: u64,
) {
    match method {
        "turn/completed" => {
            let status = params
                .pointer("/turn/status")
                .or_else(|| params.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("completed")
                .to_string();
            {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.active_turn_id = None;
                st.pending_permissions.clear();
            }
            emit_codex(
                shared,
                events_tx,
                epoch,
                gen_id,
                AdapterEvent::ForegroundEnded {
                    stop_reason: status,
                },
            );
        }
        "thread/tokenUsage/updated" => {
            if let Some(u) = params
                .pointer("/tokenUsage/last")
                .or_else(|| params.get("usage"))
            {
                let input = u.get("inputTokens").and_then(Value::as_u64).unwrap_or(0);
                let cached = u
                    .get("cachedInputTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = u.get("outputTokens").and_then(Value::as_u64).unwrap_or(0);
                emit_codex(
                    shared,
                    events_tx,
                    epoch,
                    gen_id,
                    AdapterEvent::UsageObserved {
                        input: input.saturating_sub(cached),
                        cache_read: cached,
                        cache_write: 0,
                        output,
                    },
                );
            }
        }
        _ => {}
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "codex_actor_tests.rs"]
mod tests;
