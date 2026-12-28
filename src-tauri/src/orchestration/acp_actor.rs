//! Windowless ACP v1 / v2 capability-negotiating orchestration actor (§5.1 / TASK-10).
//!
//! Enforces strict ACP v1 vs v2 separation (`negotiate_acp_capabilities`):
//! - v1: negotiates `protocolVersion = 1`, records `loadSession` (`load_session` vs `resident_only`),
//!   NEVER silently calls `session/new` when explicit resume fails or `loadSession` is absent,
//!   validates `session/request_permission` against offered option IDs and forbids automatic
//!   `allow_always`, and concludes turns on `session/prompt` response `stopReason`.
//! - v2: separate capability negotiation rejecting v1 masquerading; idle is driven by real-time
//!   `state_update` notifications rather than v1 prompt return.

use super::acp_permission_options::Options;
use super::actor_io::{
    LineRead, MAX_STDOUT_LINE_BYTES, PendingPermission, PermissionKey, ProcessExitProof,
    prepare_windowless_command, read_bounded_line, spawn_bounded_stderr_drain,
};
use super::actor_process::ActorProcess;
use super::adapters::{
    AcpNegotiatedCapabilities, AcpProtocolVersion, AdapterEvent, AdapterEventEnvelope,
    ResumeOutcome, negotiate_acp_capabilities,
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
pub struct AcpLaunchPlan {
    pub binary: String,
    pub args: Vec<String>,
    pub worktree_cwd: PathBuf,
    pub requested_version: AcpProtocolVersion,
    pub attempt_epoch: u64,
    pub context_generation: u64,
    pub proxy_url: Option<String>,
    pub extra_env: Vec<(String, String)>,
}

struct AcpWrite {
    payload: String,
    flushed: Option<oneshot::Sender<bool>>,
}
impl From<String> for AcpWrite {
    fn from(payload: String) -> Self {
        Self {
            payload,
            flushed: None,
        }
    }
}

struct SharedAcp {
    session_id: Option<String>,
    active_prompt: Option<u64>,
    capabilities: Option<AcpNegotiatedCapabilities>,
    pending_rpc: HashMap<u64, oneshot::Sender<Result<Value, String>>>,
    pending_permissions: HashMap<PermissionKey, (PendingPermission, Options)>,
    source_seq: u64,
}

impl SharedAcp {
    fn next_seq(&mut self) -> u64 {
        self.source_seq += 1;
        self.source_seq
    }
}

pub struct AcpActor {
    attempt_epoch: u64,
    context_generation: u64,
    child: Arc<Mutex<ActorProcess>>,
    writer_tx: mpsc::UnboundedSender<AcpWrite>,
    events_tx: broadcast::Sender<AdapterEventEnvelope>,
    shared: Arc<StdMutex<SharedAcp>>,
    stderr_tail: Arc<StdMutex<String>>,
    stopped: Arc<AtomicBool>,
    next_id: AtomicU64,
    reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    writer_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl AcpActor {
    pub async fn spawn(plan: AcpLaunchPlan) -> Result<Self, OrchestrationError> {
        let mut cmd = prepare_windowless_command(
            &plan.binary,
            &plan.args,
            &plan.worktree_cwd,
            plan.proxy_url.as_deref(),
            &plan.extra_env,
        )?;
        let mut child = ActorProcess::spawn(&mut cmd, &plan.extra_env).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.acpSpawnFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.acpNoStdin",
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.acpNoStdout",
            )
        })?;
        let stderr_tail = Arc::new(StdMutex::new(String::new()));
        if let Some(err_pipe) = child.stderr.take() {
            spawn_bounded_stderr_drain(err_pipe, stderr_tail.clone());
        }

        let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<AcpWrite>();
        let (events_tx, _) = broadcast::channel::<AdapterEventEnvelope>(256);
        let shared = Arc::new(StdMutex::new(SharedAcp {
            session_id: None,
            active_prompt: None,
            capabilities: None,
            pending_rpc: HashMap::new(),
            pending_permissions: HashMap::new(),
            source_seq: 0,
        }));
        let stopped = Arc::new(AtomicBool::new(false));

        let w_stopped = stopped.clone();
        let writer_task = tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(frame) = writer_rx.recv().await {
                if w_stopped.load(Ordering::Acquire) || frame.payload.is_empty() {
                    break;
                }
                let ok = stdin.write_all(frame.payload.as_bytes()).await.is_ok()
                    && stdin.write_all(b"\n").await.is_ok()
                    && stdin.flush().await.is_ok();
                if let Some(flushed) = frame.flushed {
                    let _ = flushed.send(ok);
                }
                if !ok {
                    break;
                }
            }
            let _ = stdin.shutdown().await;
        });

        let r_shared = shared.clone();
        let r_events = events_tx.clone();
        let r_writer = writer_tx.clone();
        let reader_stopped = stopped.clone();
        let epoch = plan.attempt_epoch;
        let gen_id = plan.context_generation;
        let reader_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match read_bounded_line(&mut reader, &mut buf, MAX_STDOUT_LINE_BYTES).await {
                    Ok(LineRead::Eof) | Ok(LineRead::Truncated) | Err(_) => break,
                    Ok(LineRead::Line) => {
                        let line = String::from_utf8_lossy(&buf);
                        let Ok(val) = serde_json::from_str::<Value>(line.trim()) else {
                            continue;
                        };
                        let has_id = val.get("id").is_some_and(|v| !v.is_null());
                        let method = val.get("method").and_then(Value::as_str);
                        if let Some(session) =
                            val.pointer("/params/sessionId").and_then(Value::as_str)
                        {
                            let st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                            if st.session_id.as_deref() != Some(session) {
                                if has_id {
                                    let _=r_writer.send(json!({"jsonrpc":"2.0","id":val["id"],"error":{"code":-32602,"message":"session mismatch"}}).to_string().into());
                                }
                                continue;
                            }
                        }
                        match (has_id, method) {
                            (true, None) => {
                                if let Some(id) = val.get("id").and_then(Value::as_u64) {
                                    let tx = r_shared
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .pending_rpc
                                        .remove(&id);
                                    if let Some(tx) = tx {
                                        let res = if let Some(err) = val.get("error") {
                                            Err(err.to_string())
                                        } else {
                                            Ok(val.get("result").cloned().unwrap_or(Value::Null))
                                        };
                                        let _ = tx.send(res);
                                    }
                                }
                            }
                            (true, Some("session/request_permission")) => {
                                let raw_id = val["id"].clone();
                                let id_str = raw_id
                                    .as_str()
                                    .map(ToOwned::to_owned)
                                    .unwrap_or_else(|| raw_id.to_string());
                                let params = val.get("params").cloned().unwrap_or(json!({}));
                                let Some(options) = Options::parse(&params["options"]) else {
                                    let _ = r_writer.send(json!({"jsonrpc":"2.0","id":raw_id,"error":{"code":-32602,"message":"invalid permission options"}}).to_string().into());
                                    continue;
                                };
                                let tool_name = params
                                    .pointer("/toolCall/title")
                                    .and_then(Value::as_str)
                                    .unwrap_or("acp_tool")
                                    .to_string();
                                let call_id = params
                                    .pointer("/toolCall/toolCallId")
                                    .and_then(Value::as_str)
                                    .map(ToOwned::to_owned);
                                {
                                    let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                                    if st
                                        .session_id
                                        .as_deref()
                                        .is_none_or(|sid| params["sessionId"].as_str() != Some(sid))
                                        || st.active_prompt.is_none()
                                        || call_id.as_deref().is_none_or(str::is_empty)
                                        || st
                                            .pending_permissions
                                            .values()
                                            .any(|(p, _)| p.raw_request_id == raw_id)
                                    {
                                        let _ = r_writer.send(json!({"jsonrpc":"2.0","id":raw_id,"error":{"code":-32602,"message":"unbound or duplicate permission request"}}).to_string().into());
                                        continue;
                                    }
                                    let key = PermissionKey {
                                        actor_generation: gen_id,
                                        provider_request_id: id_str,
                                        session_ref: st.session_id.clone().unwrap_or_default(),
                                        turn_ref: st.active_prompt.map(|id| format!("acp-{id}")),
                                        tool_call_id: call_id,
                                    };
                                    st.pending_permissions.insert(
                                        key.clone(),
                                        (
                                            PendingPermission {
                                                key,
                                                raw_request_id: raw_id.clone(),
                                                tool_name: tool_name.clone(),
                                                tool_input: params,
                                            },
                                            options.clone(),
                                        ),
                                    );
                                }
                                emit_acp(
                                    &r_shared,
                                    &r_events,
                                    epoch,
                                    gen_id,
                                    AdapterEvent::RequiresAction {
                                        request_id: raw_id,
                                        tool_name,
                                        offered_options: options.ids(),
                                    },
                                );
                            }
                            (true, Some(other)) => {
                                let err_resp = json!({
                                    "jsonrpc": "2.0",
                                    "id": val["id"],
                                    "error": { "code": -32601, "message": format!("unsupported ACP request {other}") }
                                })
                                .to_string();
                                let _ = r_writer.send(err_resp.into());
                            }
                            (false, Some("session/state_update")) => {
                                // ACP v2 state-driven idle signal (never mixed with v1 prompt return).
                                if plan.requested_version == AcpProtocolVersion::V2
                                    && val.pointer("/params/state").and_then(Value::as_str)
                                        == Some("idle")
                                {
                                    let stop_reason = val
                                        .pointer("/params/stopReason")
                                        .and_then(Value::as_str)
                                        .unwrap_or("error:missing_stop_reason")
                                        .to_string();
                                    emit_acp(
                                        &r_shared,
                                        &r_events,
                                        epoch,
                                        gen_id,
                                        AdapterEvent::ForegroundEnded { stop_reason },
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
            for (_, tx) in st.pending_rpc.drain() {
                let _ = tx.send(Err("acp stdout closed".into()));
            }
            st.pending_permissions.clear();
            drop(st);
            if !reader_stopped.load(Ordering::Acquire) {
                emit_acp(
                    &r_shared,
                    &r_events,
                    epoch,
                    gen_id,
                    AdapterEvent::Disconnected {
                        reason: "acp_transport_closed".into(),
                    },
                );
            }
        });

        let actor = Self {
            attempt_epoch: plan.attempt_epoch,
            context_generation: plan.context_generation,
            child: Arc::new(Mutex::new(child)),
            writer_tx,
            events_tx,
            shared,
            stderr_tail,
            stopped,
            next_id: AtomicU64::new(1),
            reader_task: Mutex::new(Some(reader_task)),
            writer_task: Mutex::new(Some(writer_task)),
        };
        if let Err(error) = actor.initialize(plan.requested_version).await {
            use super::provider_guard::FreshHome;
            FreshHome::after_failed_start(
                FreshHome::from_env(&plan.extra_env).as_ref(),
                actor.stop().await,
            );
            return Err(error);
        }
        Ok(actor)
    }

    async fn write_frame(&self, method: &str, payload: String) -> Result<(), OrchestrationError> {
        let (tx, rx) = oneshot::channel();
        super::launch_admission::enqueue(method, || {
            self.writer_tx
                .send(AcpWrite {
                    payload,
                    flushed: Some(tx),
                })
                .map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.acpWriterClosed",
                    )
                })
        })?;
        if matches!(
            tokio::time::timeout(Duration::from_secs(5), rx).await,
            Ok(Ok(true))
        ) {
            Ok(())
        } else {
            Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.acpWriterClosed",
            ))
        }
    }

    async fn begin_rpc(
        &self,
        method: &str,
        params: Value,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, String>>), OrchestrationError> {
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let (tx, rx) = oneshot::channel();
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if method == "session/prompt" {
                if st.active_prompt.is_some() || self.stopped.load(Ordering::Acquire) {
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.turnAlreadyActive",
                    ));
                }
                st.active_prompt = Some(id);
            }
            st.pending_rpc.insert(id, tx);
        }
        let payload = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
        if let Err(err) = self.write_frame(method, payload).await {
            self.shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pending_rpc
                .remove(&id);
            return Err(err);
        }
        Ok((id, rx))
    }

    async fn wait_rpc(
        &self,
        id: u64,
        rx: oneshot::Receiver<Result<Value, String>>,
        timeout_secs: u64,
    ) -> Result<Value, OrchestrationError> {
        let response = tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await;
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_rpc
            .remove(&id);
        match response {
            Ok(Ok(Ok(value))) => Ok(value),
            Ok(Ok(Err(msg))) => {
                Err(
                    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpRpcError")
                        .with_details(json!({"reason":msg})),
                )
            }
            _ => Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.acpRpcTimeout",
            )),
        }
    }

    async fn send_rpc(&self, method: &str, params: Value) -> Result<Value, OrchestrationError> {
        let (id, rx) = self.begin_rpc(method, params).await?;
        self.wait_rpc(id, rx, 15).await
    }

    async fn initialize(
        &self,
        requested: AcpProtocolVersion,
    ) -> Result<AcpNegotiatedCapabilities, OrchestrationError> {
        let req_ver = match requested {
            AcpProtocolVersion::V1 => 1,
            AcpProtocolVersion::V2 => 2,
        };
        let res = self
            .send_rpc(
                "initialize",
                json!({
                    "protocolVersion": req_ver,
                    "clientCapabilities": {},
                    "clientInfo": { "name": "taomni-orch", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        let reported = res
            .get("protocolVersion")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let load_session = res
            .pointer("/agentCapabilities/loadSession")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let v2_resume = res
            .pointer("/agentCapabilities/sessionResumeV2")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let caps = negotiate_acp_capabilities(requested, reported, load_session, v2_resume)?;
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities = Some(caps.clone());
        emit_acp(
            &self.shared,
            &self.events_tx,
            self.attempt_epoch,
            self.context_generation,
            AdapterEvent::Initialized {
                provider: format!("acp-{req_ver}"),
                version: res
                    .pointer("/agentInfo/version")
                    .and_then(Value::as_str)
                    .unwrap_or("1.0")
                    .into(),
            },
        );
        Ok(caps)
    }

    pub fn negotiated(&self) -> Option<AcpNegotiatedCapabilities> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities
            .clone()
    }

    /// Create a new session OR explicitly resume via `session/load` (v1) when supported.
    /// NEVER silently falls back to `session/new` when resume is requested without `loadSession`!
    pub async fn ensure_session(
        &self,
        resume_session_id: Option<&str>,
        cwd: &str,
    ) -> Result<(String, ResumeOutcome), OrchestrationError> {
        let caps = self.negotiated().ok_or_else(|| {
            OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpNotInitialized")
        })?;
        if let Some(resume) = resume_session_id.map(str::trim).filter(|s| !s.is_empty()) {
            if !caps.load_session {
                return Ok((String::new(), ResumeOutcome::Incompatible));
            }
            let res = self
                .send_rpc(
                    "session/load",
                    json!({ "sessionId": resume, "cwd": cwd, "mcpServers": [] }),
                )
                .await;
            return match res {
                Ok(result) if result.get("sessionId").is_none_or(|id| id == resume) => {
                    self.shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .session_id = Some(resume.to_string());
                    Ok((resume.to_string(), ResumeOutcome::Resumed))
                }
                _ => Ok((String::new(), ResumeOutcome::ContextMissing)),
            };
        }
        let val = self
            .send_rpc("session/new", json!({ "cwd": cwd, "mcpServers": [] }))
            .await?;
        let sid = val
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.acpMissingSessionId",
                )
            })?
            .to_string();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id = Some(sid.clone());
        Ok((sid, ResumeOutcome::Resumed))
    }

    async fn begin_prompt(
        &self,
        text: &str,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, String>>), OrchestrationError> {
        let sid = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id
            .clone()
            .ok_or_else(|| {
                OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpNoSession")
            })?;
        self.begin_rpc(
            "session/prompt",
            json!({"sessionId":sid,"prompt":[{"type":"text","text":text}]}),
        )
        .await
    }

    pub(super) async fn submit_supervised_prompt(
        self: &Arc<Self>,
        text: &str,
    ) -> Result<(), OrchestrationError> {
        let (id, rx) = self.begin_prompt(text).await?;
        let actor = self.clone();
        tokio::spawn(async move {
            if actor.finish_prompt(id, rx).await.is_err() {
                emit_acp(
                    &actor.shared,
                    &actor.events_tx,
                    actor.attempt_epoch,
                    actor.context_generation,
                    AdapterEvent::Disconnected {
                        reason: "acp_prompt_unconfirmed".into(),
                    },
                );
            }
        });
        Ok(())
    }

    pub async fn prompt(&self, text: &str) -> Result<String, OrchestrationError> {
        let (id, rx) = self.begin_prompt(text).await?;
        self.finish_prompt(id, rx).await
    }

    async fn finish_prompt(
        &self,
        id: u64,
        rx: oneshot::Receiver<Result<Value, String>>,
    ) -> Result<String, OrchestrationError> {
        let res = self.wait_rpc(id, rx, 1800).await?;
        let stop_reason = res
            .get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or("error:missing_stop_reason")
            .to_string();
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if st.active_prompt != Some(id) {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleActorGeneration",
            ));
        }
        // ACP v1 has no independent prompt/start ACK. Only a valid native
        // response confirms acceptance; the transport flush alone is not it.
        let turn = format!("acp-{id}");
        let mut events = vec![AdapterEvent::PromptAccepted {
            turn_id: turn.clone(),
        }];
        if st
            .capabilities
            .as_ref()
            .is_some_and(|caps| caps.version == AcpProtocolVersion::V1)
        {
            st.active_prompt = None;
            st.pending_permissions.clear();
            events.push(AdapterEvent::ForegroundEnded {
                stop_reason: stop_reason.clone(),
            });
        }
        for event in events {
            let env = AdapterEventEnvelope {
                attempt_epoch: self.attempt_epoch,
                context_generation: self.context_generation,
                session_ref: st.session_id.clone().unwrap_or_default(),
                turn_ref: Some(turn.clone()),
                source_seq: st.next_seq(),
                event,
            };
            let _ = self.events_tx.send(env);
        }
        Ok(stop_reason)
    }

    /// Resolve opaque ACP option IDs using the offered one-shot kinds.
    pub(super) async fn answer_once(
        &self,
        key: &PermissionKey,
        allow: bool,
    ) -> Result<(), OrchestrationError> {
        let choice = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.pending_permissions
                .get(key)
                .and_then(|(_, options)| options.once(allow))
                .map(str::to_owned)
        };
        match choice {
            Some(id) => self.answer_permission(key, &id, false).await,
            None if !allow => {
                let (pending, _) = self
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
                self.write_frame("permission",json!({"jsonrpc":"2.0","id":pending.raw_request_id,"result":{"outcome":{"outcome":"cancelled"}}}).to_string()).await
            }
            None => Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.acpOptionNotOffered",
            )),
        }
    }

    pub async fn answer_permission(
        &self,
        key: &PermissionKey,
        option_id: &str,
        _user_explicitly_chose_always: bool,
    ) -> Result<(), OrchestrationError> {
        let pending = {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let (_, options) = st.pending_permissions.get(key).ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.permissionNotPending",
                )
            })?;
            options.verify(option_id)?;
            st.pending_permissions.remove(key).unwrap().0
        };
        self.write_frame("permission",json!({"jsonrpc":"2.0","id":pending.raw_request_id,"result":{"outcome":{"outcome":"selected","optionId":option_id}}}).to_string()).await
    }

    pub fn pending_permissions(&self) -> Vec<PendingPermission> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_permissions
            .values()
            .map(|(p, _)| p.clone())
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
        let sid = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id
            .clone();
        if let Some(sid) = sid {
            let _ = self
                .write_frame(
                    "session/cancel",
                    json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}})
                        .to_string(),
                )
                .await;
        }
        self.stopped.store(true, Ordering::Release);
        let _ = self.writer_tx.send(String::new().into());
        if let Some(h) = self.writer_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_millis(400), h).await;
        }
        let proof = self.child.lock().await.stop().await;
        if let Some(h) = self.reader_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), h).await;
        }
        proof
    }
}

impl Drop for AcpActor {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut child) = self.child.try_lock() {
            child.terminate_now();
        }
    }
}

fn emit_acp(
    shared: &Arc<StdMutex<SharedAcp>>,
    tx: &broadcast::Sender<AdapterEventEnvelope>,
    epoch: u64,
    gen_id: u64,
    event: AdapterEvent,
) {
    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    let env = {
        let seq = st.next_seq();
        AdapterEventEnvelope {
            attempt_epoch: epoch,
            context_generation: gen_id,
            session_ref: st.session_id.clone().unwrap_or_default(),
            turn_ref: st.active_prompt.map(|id| format!("acp-{id}")),
            source_seq: seq,
            event,
        }
    };
    let _ = tx.send(env);
}

#[cfg(all(test, target_os = "linux"))]
#[path = "acp_actor_tests.rs"]
mod tests;
