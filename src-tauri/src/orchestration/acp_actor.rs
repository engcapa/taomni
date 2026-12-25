//! Windowless ACP v1 / v2 capability-negotiating orchestration actor (§5.1 / TASK-10).
//!
//! Enforces strict ACP v1 vs v2 separation (`negotiate_acp_capabilities`):
//! - v1: negotiates `protocolVersion = 1`, records `loadSession` (`load_session` vs `resident_only`),
//!   NEVER silently calls `session/new` when explicit resume fails or `loadSession` is absent,
//!   validates `session/request_permission` against offered option IDs and forbids automatic
//!   `allow_always`, and concludes turns on `session/prompt` response `stopReason`.
//! - v2: separate capability negotiation rejecting v1 masquerading; idle is driven by real-time
//!   `state_update` notifications rather than v1 prompt return.

use super::actor_io::{
    DEFAULT_STOP_GRACE_MS, LineRead, MAX_STDOUT_LINE_BYTES, PendingPermission, PermissionKey,
    ProcessExitProof, configure_windowless_command, read_bounded_line, spawn_bounded_stderr_drain,
    terminate_process_group,
};
use super::adapters::{
    AcpNegotiatedCapabilities, AcpProtocolVersion, AdapterEvent, AdapterEventEnvelope,
    LivenessState, ResumeOutcome, negotiate_acp_capabilities, validate_acp_permission_choice,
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

struct SharedAcp {
    session_id: Option<String>,
    capabilities: Option<AcpNegotiatedCapabilities>,
    pending_rpc: HashMap<u64, oneshot::Sender<Result<Value, String>>>,
    pending_permissions: HashMap<PermissionKey, (PendingPermission, Vec<String>)>,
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
    pid: Option<u32>,
    child: Arc<Mutex<Option<Child>>>,
    writer_tx: mpsc::UnboundedSender<String>,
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
        let mut cmd = configure_windowless_command(
            &plan.binary,
            &plan.args,
            &plan.worktree_cwd,
            plan.proxy_url.as_deref(),
            &plan.extra_env,
        )?;
        let mut child = cmd.spawn().map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.acpSpawnFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let pid = child.id();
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

        let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<String>();
        let (events_tx, _) = broadcast::channel::<AdapterEventEnvelope>(256);
        let shared = Arc::new(StdMutex::new(SharedAcp {
            session_id: None,
            capabilities: None,
            pending_rpc: HashMap::new(),
            pending_permissions: HashMap::new(),
            source_seq: 0,
        }));
        let stopped = Arc::new(AtomicBool::new(false));

        let w_stopped = stopped.clone();
        let writer_task = tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(payload) = writer_rx.recv().await {
                if w_stopped.load(Ordering::Acquire) {
                    break;
                }
                if stdin.write_all(payload.as_bytes()).await.is_err()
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
        let r_writer = writer_tx.clone();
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
                                let options: Vec<String> = params
                                    .get("options")
                                    .and_then(Value::as_array)
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|o| {
                                                o.get("optionId")
                                                    .or_else(|| o.get("id"))
                                                    .and_then(Value::as_str)
                                                    .map(ToOwned::to_owned)
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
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
                                    let key = PermissionKey {
                                        actor_generation: gen_id,
                                        provider_request_id: id_str,
                                        session_ref: st.session_id.clone().unwrap_or_default(),
                                        turn_ref: None,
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
                                        offered_options: options,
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
                                let _ = r_writer.send(err_resp);
                            }
                            (false, Some("session/state_update")) => {
                                // ACP v2 state-driven idle signal (never mixed with v1 prompt return).
                                if val.pointer("/params/state").and_then(Value::as_str)
                                    == Some("idle")
                                {
                                    let stop_reason = val
                                        .pointer("/params/stopReason")
                                        .and_then(Value::as_str)
                                        .unwrap_or("end_turn")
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
        });

        let actor = Self {
            attempt_epoch: plan.attempt_epoch,
            context_generation: plan.context_generation,
            pid,
            child: Arc::new(Mutex::new(Some(child))),
            writer_tx,
            events_tx,
            shared,
            stderr_tail,
            stopped,
            next_id: AtomicU64::new(1),
            reader_task: Mutex::new(Some(reader_task)),
            writer_task: Mutex::new(Some(writer_task)),
        };
        actor.initialize(plan.requested_version).await?;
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
        self.writer_tx.send(payload).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.acpWriterClosed",
            )
        })?;
        match tokio::time::timeout(Duration::from_secs(15), rx).await {
            Ok(Ok(Ok(val))) => Ok(val),
            Ok(Ok(Err(msg))) => {
                Err(
                    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpRpcError")
                        .with_details(json!({ "reason": msg })),
                )
            }
            _ => Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.acpRpcTimeout",
            )),
        }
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
                Ok(_) => {
                    self.shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .session_id = Some(resume.to_string());
                    Ok((resume.to_string(), ResumeOutcome::Resumed))
                }
                Err(_) => Ok((String::new(), ResumeOutcome::ContextMissing)),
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

    pub async fn prompt(&self, text: &str) -> Result<String, OrchestrationError> {
        let (sid, version) = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (
                st.session_id.clone().ok_or_else(|| {
                    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpNoSession")
                })?,
                st.capabilities
                    .as_ref()
                    .map(|c| c.version)
                    .unwrap_or(AcpProtocolVersion::V1),
            )
        };
        let res = self
            .send_rpc(
                "session/prompt",
                json!({
                    "sessionId": sid,
                    "prompt": [{ "type": "text", "text": text }]
                }),
            )
            .await?;
        let stop_reason = res
            .get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or("end_turn")
            .to_string();
        // Only ACP v1 concludes foreground work on prompt response; v2 waits for `state_update: idle`.
        if version == AcpProtocolVersion::V1 {
            emit_acp(
                &self.shared,
                &self.events_tx,
                self.attempt_epoch,
                self.context_generation,
                AdapterEvent::ForegroundEnded {
                    stop_reason: stop_reason.clone(),
                },
            );
        }
        Ok(stop_reason)
    }

    /// Answer a pending ACP permission strictly verifying offered option IDs and blocking automatic `allow_always`.
    pub async fn answer_permission(
        &self,
        key: &PermissionKey,
        option_id: &str,
        user_explicitly_chose_always: bool,
    ) -> Result<(), OrchestrationError> {
        let (pending, offered) = self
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
        validate_acp_permission_choice(&offered, option_id, user_explicitly_chose_always)?;
        let resp = json!({
            "jsonrpc": "2.0",
            "id": pending.raw_request_id,
            "result": { "outcome": { "outcome": "selected", "optionId": option_id } }
        })
        .to_string();
        self.writer_tx.send(resp).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.acpWriterClosed",
            )
        })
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
        if let Some(sid) = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id
            .clone()
        {
            let _ = self.writer_tx.send(
                json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": sid } })
                    .to_string(),
            );
        }
        self.stopped.store(true, Ordering::Release);
        let _ = self.writer_tx.send(String::new());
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

impl Drop for AcpActor {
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

fn emit_acp(
    shared: &Arc<StdMutex<SharedAcp>>,
    tx: &broadcast::Sender<AdapterEventEnvelope>,
    epoch: u64,
    gen_id: u64,
    event: AdapterEvent,
) {
    let env = {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        let seq = st.next_seq();
        AdapterEventEnvelope {
            attempt_epoch: epoch,
            context_generation: gen_id,
            session_ref: st.session_id.clone().unwrap_or_default(),
            turn_ref: None,
            source_seq: seq,
            event,
        }
    };
    let _ = tx.send(env);
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::path::Path;

    fn write_fake_acp(dir: &Path) -> PathBuf {
        let script = dir.join("fake_acp.py");
        let code = r#"#!/usr/bin/env python3
import json, os, sys
def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
ver = int(os.environ.get("FAKE_ACP_VER", "1"))
load_ok = os.environ.get("FAKE_ACP_LOAD", "0") == "1"
for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    m, mid = msg.get("method"), msg.get("id")
    if m == "initialize":
        emit({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":ver,"agentInfo":{"name":"fake-acp","version":"1.2"},"agentCapabilities":{"loadSession":load_ok}}})
    elif m == "session/new":
        emit({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"acp-s1"}})
    elif m == "session/prompt":
        txt = msg["params"]["prompt"][0]["text"]
        if txt.startswith("WRITE:"):
            fname = txt.split(":",1)[1]
            emit({"jsonrpc":"2.0","id":"perm-acp-1","method":"session/request_permission","params":{"toolCall":{"toolCallId":"tc-1","title":"Write"},"options":[{"optionId":"allow_once"},{"optionId":"allow_always"},{"optionId":"reject_once"}]}})
            resp = json.loads(sys.stdin.readline())
            opt = resp["result"]["outcome"]["optionId"]
            if opt == "allow_once":
                with open(os.path.join(os.getcwd(), fname), "w") as fh:
                    fh.write("acp-wrote")
        emit({"jsonrpc":"2.0","id":mid,"result":{"stopReason":"end_turn"}})
"#;
        std::fs::write(&script, code).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[tokio::test]
    async fn acp_v1_two_turns_resident_only_permission_guard_and_v2_mismatch_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let wt = dir.path().join("wt-acp");
        std::fs::create_dir_all(&wt).unwrap();
        let bin = write_fake_acp(dir.path());

        // Requesting ACP v2 against a v1 server MUST fail negotiation (never masquerade!).
        let mismatch = AcpActor::spawn(AcpLaunchPlan {
            binary: bin.to_string_lossy().into_owned(),
            args: vec![],
            worktree_cwd: wt.clone(),
            requested_version: AcpProtocolVersion::V2,
            attempt_epoch: 1,
            context_generation: 1,
            proxy_url: None,
            extra_env: vec![("FAKE_ACP_VER".into(), "1".into())],
        })
        .await;
        assert_eq!(mismatch.err().unwrap().code, ErrorCode::Conflict);

        // ACP v1 without loadSession -> resident_only; explicit resume returns Incompatible!
        let actor = Arc::new(
            AcpActor::spawn(AcpLaunchPlan {
                binary: bin.to_string_lossy().into_owned(),
                args: vec![],
                worktree_cwd: wt.clone(),
                requested_version: AcpProtocolVersion::V1,
                attempt_epoch: 1,
                context_generation: 1,
                proxy_url: None,
                extra_env: vec![
                    ("FAKE_ACP_VER".into(), "1".into()),
                    ("FAKE_ACP_LOAD".into(), "0".into()),
                ],
            })
            .await
            .unwrap(),
        );
        assert_eq!(actor.negotiated().unwrap().resume_strategy, "resident_only");
        assert_eq!(
            actor
                .ensure_session(Some("old-sid"), &wt.to_string_lossy())
                .await
                .unwrap()
                .1,
            ResumeOutcome::Incompatible
        );
        let (sid, _) = actor
            .ensure_session(None, &wt.to_string_lossy())
            .await
            .unwrap();
        assert_eq!(sid, "acp-s1");

        // Turn 1: auto-picking allow_always is denied; explicit allow_once writes file on disk.
        let mut rx = actor.subscribe();
        let actor_prompt = actor.clone();
        let prompt_task =
            tokio::spawn(async move { actor_prompt.prompt("WRITE:acp_ok.txt").await });
        loop {
            if matches!(
                rx.recv().await.unwrap().event,
                AdapterEvent::RequiresAction { .. }
            ) {
                break;
            }
        }
        let k1 = actor.pending_permissions()[0].key.clone();
        // Calling allow_always without user_explicitly_chose_always is blocked!
        assert_eq!(
            validate_acp_permission_choice(
                &["allow_once".into(), "allow_always".into()],
                "allow_always",
                false
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
        actor
            .answer_permission(&k1, "allow_once", false)
            .await
            .unwrap();
        assert_eq!(prompt_task.await.unwrap().unwrap(), "end_turn");
        assert_eq!(
            std::fs::read_to_string(wt.join("acp_ok.txt")).unwrap(),
            "acp-wrote"
        );

        // Turn 2: reject_once leaves disk clean.
        let actor_prompt2 = actor.clone();
        let prompt_task2 =
            tokio::spawn(async move { actor_prompt2.prompt("WRITE:acp_no.txt").await });
        loop {
            if matches!(
                rx.recv().await.unwrap().event,
                AdapterEvent::RequiresAction { .. }
            ) {
                break;
            }
        }
        let k2 = actor.pending_permissions()[0].key.clone();
        actor
            .answer_permission(&k2, "reject_once", false)
            .await
            .unwrap();
        assert_eq!(prompt_task2.await.unwrap().unwrap(), "end_turn");
        assert!(!wt.join("acp_no.txt").exists());
        assert!(actor.stop().await.confirmed_exited);
    }
}
