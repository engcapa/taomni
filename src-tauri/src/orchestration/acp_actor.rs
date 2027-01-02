//! Windowless ACP v1 / v2 capability-negotiating orchestration actor (§5.1 / TASK-10).
//!
//! Enforces strict ACP v1 vs v2 separation (`negotiate_acp_capabilities`):
//! - v1: negotiates `protocolVersion = 1`, records `loadSession` (`load_session` vs `resident_only`),
//!   NEVER silently calls `session/new` when explicit resume fails or `loadSession` is absent,
//!   validates `session/request_permission` against offered option IDs and forbids automatic
//!   `allow_always`, and concludes turns on `session/prompt` response `stopReason`.
//! - v2: separate capability negotiation rejecting v1 masquerading; idle is driven by real-time
//!   `state_update` notifications rather than v1 prompt return.

#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
#[path = "acp_output_delivery.rs"]
mod output_delivery;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
#[path = "acp_output_review.rs"]
pub(crate) mod output_review;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
#[path = "acp_output_wire.rs"]
mod output_wire;
#[path = "acp_reader.rs"]
mod reader;
#[cfg(target_os = "linux")]
#[path = "acp_reconnect.rs"]
pub(super) mod reconnect;
#[cfg(target_os = "linux")]
#[path = "acp_resident_answer.rs"]
mod resident_answer;
#[path = "acp_session.rs"]
mod session;
#[path = "acp_transport.rs"]
mod transport;
#[path = "acp_v2.rs"]
mod v2;
use super::acp_permission_options::Options;
use super::actor_io::{
    LineRead, MAX_STDOUT_LINE_BYTES, PendingPermission, PermissionKey, ProcessExitProof,
    prepare_windowless_command, read_bounded_line, spawn_bounded_stderr_drain,
};
#[path = "acp_process.rs"]
mod process;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
#[path = "acp_text_binding.rs"]
mod text_binding;
#[cfg(all(any(windows, target_os = "macos", target_os = "linux"), test))]
#[path = "acp_text_hosted.rs"]
mod text_hosted;
use super::adapters::{
    AcpNegotiatedCapabilities, AcpProtocolVersion, AdapterEvent, AdapterEventEnvelope,
    ResumeOutcome, negotiate_acp_capabilities,
};
use super::contract::{ErrorCode, OrchestrationError};
use process::{Process, Transport};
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

#[path = "acp_writer.rs"]
mod writer;
use writer::AcpWrite;
#[cfg(target_os = "linux")]
#[path = "acp_control.rs"]
pub(crate) mod control;
#[cfg(target_os = "linux")]
#[path = "acp_decision.rs"]
pub(crate) mod decision;

struct SharedAcp {
    #[cfg(target_os = "linux")]
    resident_identity: Option<String>,
    v2: v2::State,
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
    child: Arc<Mutex<Process>>,
    writer_tx: mpsc::UnboundedSender<AcpWrite>,
    events_tx: broadcast::Sender<AdapterEventEnvelope>,
    shared: Arc<StdMutex<SharedAcp>>,
    stderr_tail: Arc<StdMutex<String>>,
    stopped: Arc<AtomicBool>,
    close_result: Mutex<Option<bool>>,
    #[cfg(target_os = "linux")]
    pub(in crate::orchestration) resident_answers: Mutex<()>,
    pub(super) peer_pin: Option<super::acp_peer::Pin>,
    pub(in crate::orchestration) initial_material:
        std::sync::OnceLock<Arc<super::acp_document::Original>>,
    next_id: AtomicU64,
    reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    writer_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl AcpActor {
    #[cfg(target_os = "linux")]
    pub(in crate::orchestration) fn managed_images_current(&self) -> bool {
        let Some(pin) = self.peer_pin.as_ref().filter(|pin| !pin.text_only()) else {
            return true;
        };
        self.child.try_lock().is_ok_and(
            |process| matches!(&*process, Process::Standard(child) if child.acp_matches(pin)),
        )
    }

    #[cfg(target_os = "linux")]
    pub(in crate::orchestration) fn managed_images_match_paths(
        &self,
        program: &std::path::Path,
        cli: &std::path::Path,
    ) -> bool {
        let Some(pin) = self.peer_pin.as_ref().filter(|pin| !pin.text_only()) else {
            return false;
        };
        self.child.try_lock().is_ok_and(|process| {
            matches!(&*process, Process::Standard(child) if child.acp_matches_paths(pin, program, cli))
        })
    }

    pub(super) fn transport_live(&self) -> bool {
        #[cfg(target_os = "linux")]
        if !self.managed_images_current() {
            return false;
        }
        if self.stopped.load(Ordering::Acquire) {
            return false;
        }
        for task in [&self.reader_task, &self.writer_task] {
            let Ok(guard) = task.try_lock() else {
                return false;
            };
            if guard.as_ref().is_none_or(|t| t.is_finished()) {
                return false;
            }
        }
        self.child.try_lock().is_ok_and(|mut proc| proc.running())
    }

    pub async fn spawn(plan: AcpLaunchPlan) -> Result<Self, OrchestrationError> {
        let peer_pin = if plan.requested_version == AcpProtocolVersion::V2
            && plan
                .extra_env
                .iter()
                .any(|(name, _)| name == "TAOMNI_MANAGED_PROVIDER")
        {
            Some(super::acp_peer::Pin::configured()?)
        } else {
            None
        };
        let text_only = peer_pin
            .as_ref()
            .is_some_and(super::acp_peer::Pin::text_only);
        let Transport {
            owner: child,
            stdin,
            stdout,
            stderr,
        } = Transport::spawn(&plan, peer_pin.as_ref()).await?;
        let stderr_tail = Arc::new(StdMutex::new(String::new()));
        if let Some(err_pipe) = stderr {
            spawn_bounded_stderr_drain(err_pipe, stderr_tail.clone());
        }

        let (writer_tx, writer_rx) = mpsc::unbounded_channel::<AcpWrite>();
        let (events_tx, _) = broadcast::channel::<AdapterEventEnvelope>(256);
        let shared = Arc::new(StdMutex::new(SharedAcp {
            #[cfg(target_os = "linux")]
            resident_identity: None,
            v2: Default::default(),
            session_id: None,
            active_prompt: None,
            capabilities: None,
            pending_rpc: HashMap::new(),
            pending_permissions: HashMap::new(),
            source_seq: 0,
        }));
        #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
        if text_only {
            shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .v2
                .capture_text();
        }
        #[cfg(target_os = "linux")]
        if let Some(pin) = peer_pin.as_ref().filter(|pin| pin.background_resume()) {
            let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
            if pin.background_tree_history_resume() {
                state.v2.enable_background_tree_history();
            } else if pin.background_tree_resume() {
                state.v2.enable_background_tree();
            } else if pin.background_history_resume() {
                state.v2.enable_background_history();
            } else {
                state.v2.enable_background_resume();
            }
        }
        let stopped = Arc::new(AtomicBool::new(false));

        let writer_task = writer::start(stdin, writer_rx, stopped.clone());

        let reader_task = reader::start(
            &plan,
            stdout,
            text_only,
            shared.clone(),
            events_tx.clone(),
            writer_tx.clone(),
            stopped.clone(),
        );

        let actor = Self {
            attempt_epoch: plan.attempt_epoch,
            context_generation: plan.context_generation,
            child: Arc::new(Mutex::new(child)),
            writer_tx,
            events_tx,
            shared,
            stderr_tail,
            stopped,
            close_result: Mutex::new(None),
            #[cfg(target_os = "linux")]
            resident_answers: Mutex::new(()),
            peer_pin,
            initial_material: Default::default(),
            next_id: AtomicU64::new(1),
            reader_task: Mutex::new(Some(reader_task)),
            writer_task: Mutex::new(Some(writer_task)),
        };
        let initialize = async {
            #[cfg(target_os = "linux")]
            if !actor.managed_images_current() {
                return Err(super::provider_private::unavailable());
            }
            actor.initialize(plan.requested_version).await?;
            #[cfg(target_os = "linux")]
            if !actor.managed_images_current() {
                return Err(super::provider_private::unavailable());
            }
            Ok(())
        }
        .await;
        if let Err(error) = initialize {
            use super::provider_guard::FreshHome;
            FreshHome::after_failed_start(
                FreshHome::from_env(&plan.extra_env).as_ref(),
                actor.stop().await,
            );
            return Err(error);
        }
        Ok(actor)
    }

    async fn begin_rpc(
        &self,
        method: &str,
        params: Value,
        admitted: Option<Box<dyn FnOnce() -> bool + Send>>,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, String>>), OrchestrationError> {
        self.begin_packet(method, params, admitted, None).await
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
        let (id, rx) = self.begin_rpc(method, params, None).await?;
        self.wait_rpc(id, rx, 15).await
    }

    pub fn negotiated(&self) -> Option<AcpNegotiatedCapabilities> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities
            .clone()
    }

    async fn begin_prompt(
        &self,
        text: &str,
        mut attachment: Option<super::acp_document::Attachment>,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, String>>), OrchestrationError> {
        #[cfg(target_os = "linux")]
        if !self.managed_images_current() {
            return Err(super::provider_private::unavailable());
        }
        let sid = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id
            .clone()
            .ok_or_else(|| {
                OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpNoSession")
            })?;
        let mut prompt = vec![json!({"type":"text","text":text})];
        let prelude = attachment.as_mut().and_then(|a| a.prelude.take());
        let check = attachment.as_mut().and_then(|a| a.write_check.take());
        let admitted = attachment.map(|attachment| {
            prompt.push(json!({"type":"text","text":attachment.block}));
            attachment.admitted
        });
        self.begin_checked(
            "session/prompt",
            json!({"sessionId":sid,"prompt":prompt}),
            admitted,
            prelude,
            check,
        )
        .await
    }

    pub(super) async fn submit_initial_prompt(
        self: &Arc<Self>,
        claim: &super::scheduler::ClaimedDispatch,
        text: &str,
    ) -> Result<(), OrchestrationError> {
        // A cancelled startup must disarm a queued or staging snapshot
        // before the writer can publish it to the isolated process.
        let live = Arc::new(AtomicBool::new(true));
        let _disarm = scopeguard::guard(live.clone(), |flag| flag.store(false, Ordering::Release));
        let attachment = super::acp_document::prepare(self, claim, text, live)?;
        self.submit_turn(text, attachment).await
    }

    pub(super) async fn submit_supervised_prompt(
        self: &Arc<Self>,
        text: &str,
    ) -> Result<(), OrchestrationError> {
        self.submit_turn(text, None).await
    }

    async fn submit_turn(
        self: &Arc<Self>,
        text: &str,
        attachment: Option<super::acp_document::Attachment>,
    ) -> Result<(), OrchestrationError> {
        let (id, rx) = self.begin_prompt(text, attachment).await?;
        self.finish_supervised(id, rx);
        Ok(())
    }

    fn finish_supervised(self: &Arc<Self>, id: u64, rx: oneshot::Receiver<Result<Value, String>>) {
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
    }

    pub async fn prompt(&self, text: &str) -> Result<String, OrchestrationError> {
        let (id, rx) = self.begin_prompt(text, None).await?;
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
        if st
            .capabilities
            .as_ref()
            .is_some_and(|c| c.version == AcpProtocolVersion::V2)
        {
            let message = st.v2.accept(&res)?;
            st.v2_events(
                &self.events_tx,
                self.attempt_epoch,
                self.context_generation,
                true,
            );
            return Ok(message);
        }
        // ACP v1 has no independent prompt/start ACK. Only a valid native
        // response confirms acceptance; the transport flush alone is not it.
        let turn = format!("acp-{id}");
        let mut events = vec![AdapterEvent::PromptAccepted {
            turn_id: turn.clone(),
        }];
        st.active_prompt = None;
        st.pending_permissions.clear();
        events.push(AdapterEvent::ForegroundEnded {
            stop_reason: stop_reason.clone(),
        });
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
        let mut close = self.close_result.lock().await;
        if close.is_none() {
            let mut verified = true;
            if let Some(sid) = sid {
                if self
                    .negotiated()
                    .is_some_and(|caps| caps.version == AcpProtocolVersion::V2)
                {
                    verified = matches!(tokio::time::timeout(
                        Duration::from_millis(1500),
                        self.send_rpc("session/close",json!({"sessionId":sid}))
                    ).await,Ok(Ok(result)) if result.is_object());
                } else {
                    let _ = self.write_frame(
                    "session/cancel",
                    json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}})
                        .to_string(),
                )
                .await;
                }
            }
            *close = Some(verified);
        }
        let mut proof = self.stop_transport().await;
        // A local process exit alone cannot verify a session that might
        // still own detached work. Never release its accounting hold.
        if *close == Some(false) {
            proof.confirmed_exited = false;
            proof.liveness = super::adapters::LivenessState::Unverifiable;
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
