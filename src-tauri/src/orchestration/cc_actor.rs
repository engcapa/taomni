//! Windowless single-writer Claude Code stream-json actor (§5.1–§5.2 / TASK-02, TASK-09a).
//!
//! Zero dependency on `tauri::AppHandle` or any window/WebView state.
//! Explicit `worktree_cwd` is mandatory; control frames preempt user prompts;
//! no background auto-respawn watchdog; explicit `--resume` verifies session match.

use super::actor_io::{
    DEFAULT_STOP_GRACE_MS, LineRead, MAX_STDOUT_LINE_BYTES, configure_windowless_command,
    read_bounded_line, spawn_bounded_stderr_drain, terminate_process_group,
};
pub use super::actor_io::{PendingPermission, PermissionDecision, PermissionKey, ProcessExitProof};
use super::adapters::{AdapterEvent, AdapterEventEnvelope, LivenessState, ResumeOutcome};
use super::cc_frame::{SharedState, WriterFrame, emit_envelope, handle_stdout_frame};
use super::contract::{ErrorCode, OrchestrationError};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{Mutex, broadcast, mpsc};

/// Explicit launch parameters for a windowless Claude Code orchestration actor.
#[derive(Debug, Clone)]
pub struct CcLaunchPlan {
    pub binary: String,
    pub worktree_cwd: PathBuf,
    pub attempt_epoch: u64,
    pub context_generation: u64,
    pub resume_session_id: Option<String>,
    pub permission_prompts_host: bool,
    pub restricted: bool,
    pub extra_args: Vec<String>,
    pub proxy_url: Option<String>,
    /// Non-secret environment variables only; never place auth tokens or leases here.
    pub extra_env: Vec<(String, String)>,
}

impl CcLaunchPlan {
    pub fn build_args(&self) -> Vec<String> {
        let mut args = vec![
            "--print".to_string(),
            "--input-format".to_string(),
            "stream-json".to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--verbose".to_string(),
            "--replay-user-messages".to_string(),
        ];
        if self.permission_prompts_host {
            args.push("--permission-prompts".to_string());
            args.push("host".to_string());
        }
        if self.restricted {
            args.push("--restricted".to_string());
        }
        if let Some(ref sid) = self.resume_session_id {
            if !sid.trim().is_empty() {
                args.push("--resume".to_string());
                args.push(sid.trim().to_string());
            }
        }
        args.extend(self.extra_args.iter().cloned());
        args
    }
}

/// Windowless single-writer Claude Code actor.
pub struct CcActor {
    attempt_epoch: u64,
    context_generation: u64,
    expected_resume_id: Option<String>,
    pid: Option<u32>,
    child: Arc<Mutex<Option<Child>>>,
    control_tx: mpsc::UnboundedSender<WriterFrame>,
    prompt_tx: mpsc::UnboundedSender<WriterFrame>,
    events_tx: broadcast::Sender<AdapterEventEnvelope>,
    shared: Arc<StdMutex<SharedState>>,
    stderr_tail: Arc<StdMutex<String>>,
    stopped: Arc<AtomicBool>,
    turn_counter: AtomicU64,
    reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    writer_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl CcActor {
    pub async fn spawn(plan: CcLaunchPlan) -> Result<Self, OrchestrationError> {
        let args = plan.build_args();
        let mut cmd = configure_windowless_command(
            &plan.binary,
            &args,
            &plan.worktree_cwd,
            plan.proxy_url.as_deref(),
            &plan.extra_env,
        )?;
        let mut child = cmd.spawn().map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.ccSpawnFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let pid = child.id();
        let stdin = child.stdin.take().ok_or_else(|| {
            OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.ccNoStdin")
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.ccNoStdout",
            )
        })?;
        let stderr_tail = Arc::new(StdMutex::new(String::new()));
        if let Some(stderr_pipe) = child.stderr.take() {
            spawn_bounded_stderr_drain(stderr_pipe, stderr_tail.clone());
        }

        let (control_tx, mut control_rx) = mpsc::unbounded_channel::<WriterFrame>();
        let (prompt_tx, mut prompt_rx) = mpsc::unbounded_channel::<WriterFrame>();
        let (events_tx, _) = broadcast::channel::<AdapterEventEnvelope>(256);
        let shared = Arc::new(StdMutex::new(SharedState::new()));
        let stopped = Arc::new(AtomicBool::new(false));

        let writer_stopped = stopped.clone();
        let writer_task = tokio::spawn(async move {
            let mut stdin = stdin;
            loop {
                let frame = tokio::select! {
                    biased;
                    ctrl = control_rx.recv() => match ctrl { Some(f) => f, None => break },
                    prompt = prompt_rx.recv() => match prompt { Some(f) => f, None => break },
                };
                if writer_stopped.load(Ordering::Acquire) {
                    if let Some(ack) = frame.ack {
                        let _ = ack.send(Err("actor stopped".into()));
                    }
                    break;
                }
                let res = async {
                    stdin
                        .write_all(frame.payload.as_bytes())
                        .await
                        .map_err(|e| e.to_string())?;
                    stdin.write_all(b"\n").await.map_err(|e| e.to_string())?;
                    stdin.flush().await.map_err(|e| e.to_string())
                }
                .await;
                let failed = res.is_err();
                if let Some(ack) = frame.ack {
                    let _ = ack.send(res);
                }
                if failed {
                    break;
                }
            }
            let _ = stdin.shutdown().await;
        });

        let expected_resume_id = plan
            .resume_session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let reader_shared = shared.clone();
        let reader_events = events_tx.clone();
        let reader_ctrl = control_tx.clone();
        let reader_stopped = stopped.clone();
        let reader_expected = expected_resume_id.clone();
        let attempt_epoch = plan.attempt_epoch;
        let context_generation = plan.context_generation;

        let reader_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match read_bounded_line(&mut reader, &mut buf, MAX_STDOUT_LINE_BYTES).await {
                    Ok(LineRead::Eof) => break,
                    Ok(LineRead::Truncated) => {
                        emit_envelope(
                            &reader_shared,
                            &reader_events,
                            attempt_epoch,
                            context_generation,
                            AdapterEvent::Disconnected {
                                reason: "stdout_line_limit_exceeded".into(),
                            },
                        );
                        break;
                    }
                    Err(e) => {
                        emit_envelope(
                            &reader_shared,
                            &reader_events,
                            attempt_epoch,
                            context_generation,
                            AdapterEvent::Disconnected {
                                reason: format!("stdout_read_error:{e}"),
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
                        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                            handle_stdout_frame(
                                &val,
                                attempt_epoch,
                                context_generation,
                                reader_expected.as_deref(),
                                &reader_shared,
                                &reader_events,
                                &reader_ctrl,
                            );
                        }
                    }
                }
            }

            let had_unfinished = {
                let mut st = reader_shared.lock().unwrap_or_else(|e| e.into_inner());
                st.pending_permissions.clear();
                let unfinished = st.active_turn_id.take().is_some();
                if unfinished && !reader_stopped.load(Ordering::Acquire) {
                    st.liveness = LivenessState::Unverifiable;
                } else if st.liveness == LivenessState::Live {
                    st.liveness = LivenessState::ExitedRecoverable;
                }
                unfinished
            };
            if !reader_stopped.load(Ordering::Acquire) {
                if had_unfinished {
                    emit_envelope(
                        &reader_shared,
                        &reader_events,
                        attempt_epoch,
                        context_generation,
                        AdapterEvent::Disconnected {
                            reason: "eof_before_result".into(),
                        },
                    );
                } else {
                    // R4-08: Notify supervisor if resident actor later exits after finishing a turn!
                    emit_envelope(
                        &reader_shared,
                        &reader_events,
                        attempt_epoch,
                        context_generation,
                        AdapterEvent::ProcessExited { code: None },
                    );
                }
            }
        });

        Ok(Self {
            attempt_epoch,
            context_generation,
            expected_resume_id,
            pid,
            child: Arc::new(Mutex::new(Some(child))),
            control_tx,
            prompt_tx,
            events_tx,
            shared,
            stderr_tail,
            stopped,
            turn_counter: AtomicU64::new(0),
            reader_task: Mutex::new(Some(reader_task)),
            writer_task: Mutex::new(Some(writer_task)),
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AdapterEventEnvelope> {
        self.events_tx.subscribe()
    }

    pub fn session_id(&self) -> Option<String> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id
            .clone()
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

    pub fn liveness(&self) -> LivenessState {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .liveness
    }

    pub fn resume_mismatch(&self) -> Option<ResumeOutcome> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resume_mismatch
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub async fn submit_prompt(&self, content: &str) -> Result<String, OrchestrationError> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.actorStopped",
            ));
        }
        let turn_seq = self.turn_counter.fetch_add(1, Ordering::AcqRel) + 1;
        let turn_id = format!("turn-{}-{turn_seq}", self.attempt_epoch);
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.active_turn_id.is_some() {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.turnAlreadyActive",
                ));
            }
            if st.resume_mismatch.is_some() {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.resumeContextMissing",
                ));
            }
            st.active_turn_id = Some(turn_id.clone());
            st.emitted_assistant_usage_in_turn = false;
        }

        let payload = json!({
            "type": "user",
            "message": { "role": "user", "content": content }
        })
        .to_string();
        let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
        self.prompt_tx
            .send(WriterFrame {
                payload,
                ack: Some(ack_tx),
            })
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.ccWriterClosed",
                )
            })?;
        match ack_rx.await {
            Ok(Ok(())) => Ok(turn_id),
            _ => {
                let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                st.active_turn_id = None;
                st.liveness = LivenessState::Unverifiable;
                Err(OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.ccWriteFailed",
                ))
            }
        }
    }

    pub async fn answer_permission(
        &self,
        key: &PermissionKey,
        decision: PermissionDecision,
    ) -> Result<(), OrchestrationError> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.actorStopped",
            ));
        }
        if key.actor_generation != self.context_generation {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleActorGeneration",
            ));
        }
        let pending = {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.pending_permissions.remove(key)
        };
        let Some(pending) = pending else {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.permissionNotPending",
            ));
        };
        let inner_resp = match decision {
            PermissionDecision::AllowOnce { updated_input } => json!({
                "behavior": "allow",
                "updatedInput": updated_input.unwrap_or(pending.tool_input),
            }),
            PermissionDecision::DenyOnce { message } => json!({
                "behavior": "deny",
                "message": message,
            }),
        };
        let frame = json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": pending.raw_request_id,
                "response": inner_resp,
            }
        })
        .to_string();
        let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
        self.control_tx
            .send(WriterFrame {
                payload: frame,
                ack: Some(ack_tx),
            })
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.ccWriterClosed",
                )
            })?;
        match ack_rx.await {
            Ok(Ok(())) => Ok(()),
            _ => Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.ccControlWriteFailed",
            )),
        }
    }

    pub async fn interrupt(&self) -> Result<(), OrchestrationError> {
        if self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let frame = json!({
            "type": "control_request",
            "request_id": format!("int-{}-{}", self.attempt_epoch, super::store::now_ms()),
            "request": { "subtype": "interrupt" }
        })
        .to_string();
        let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
        let _ = self.control_tx.send(WriterFrame {
            payload: frame,
            ack: Some(ack_tx),
        });
        let _ = tokio::time::timeout(Duration::from_millis(500), ack_rx).await;
        Ok(())
    }

    pub async fn verify_resume_session(&self) -> Result<ResumeOutcome, OrchestrationError> {
        let Some(expected) = self.expected_resume_id.as_deref() else {
            return Ok(ResumeOutcome::Resumed);
        };
        if self.session_id().as_deref() == Some(expected) {
            Ok(ResumeOutcome::Resumed)
        } else {
            let _ = self.stop().await;
            Ok(ResumeOutcome::ContextMissing)
        }
    }

    pub async fn stop(&self) -> ProcessExitProof {
        let _ = self.interrupt().await;
        self.stopped.store(true, Ordering::Release);
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.pending_permissions.clear();
            st.active_turn_id = None;
        }
        let _ = self.control_tx.send(WriterFrame {
            payload: String::new(),
            ack: None,
        });
        if let Some(handle) = self.writer_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_millis(500), handle).await;
        }

        let mut exit_code = None;
        let mut confirmed_exited = false;
        let mut child_guard = self.child.lock().await;
        if let Some(mut child) = child_guard.take() {
            let grace = Duration::from_millis(DEFAULT_STOP_GRACE_MS);
            match tokio::time::timeout(grace, child.wait()).await {
                Ok(Ok(status)) => {
                    exit_code = status.code();
                    confirmed_exited = true;
                }
                _ => {
                    terminate_process_group(child.id());
                    let _ = child.kill().await;
                    if let Ok(Ok(status)) =
                        tokio::time::timeout(Duration::from_secs(2), child.wait()).await
                    {
                        exit_code = status.code();
                        confirmed_exited = true;
                    }
                }
            }
        } else {
            confirmed_exited = true;
            exit_code = self
                .shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .exit_code;
        }
        drop(child_guard);

        if let Some(handle) = self.reader_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), handle).await;
        }
        let liveness = if confirmed_exited {
            LivenessState::ExitedReclaimed
        } else {
            LivenessState::Unverifiable
        };
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.exit_code = exit_code;
            st.liveness = liveness;
        }
        emit_envelope(
            &self.shared,
            &self.events_tx,
            self.attempt_epoch,
            self.context_generation,
            AdapterEvent::ProcessExited { code: exit_code },
        );
        ProcessExitProof {
            pid: self.pid,
            exit_code,
            confirmed_exited,
            liveness,
        }
    }
}

impl Drop for CcActor {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child.try_lock() {
            if let Some(mut child) = guard.take() {
                terminate_process_group(child.id());
                let _ = child.start_kill();
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "cc_actor_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "cc_d4_tests.rs"]
mod d4_tests;
