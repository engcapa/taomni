//! Main-window decisions for one live ACP v2 item or active foreground turn.
//! The worker session, provider text and RPC IDs never leave this process.
use super::{AcpActor, AcpProtocolVersion, AcpWrite, SharedAcp, v2};
use crate::orchestration::{
    acp_peer, authority,
    contract::{ErrorCode, OrchestrationError},
    grant_lineage,
    scheduler::{ClaimedDispatch, store_msg_err},
    service::OrchestrationService,
    service_client::OrchestrationClient,
    store::{OrchestrationStore, now_ms},
    supervisor::OrchestrationSupervisor,
    supervisor_actors::WorkerActor,
    worker_authority,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::oneshot;
use tokio::time::timeout;

const COMMAND: &str = "orchestration_acp_background";
type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    task_id: String,
    dispatch_id: String,
    #[serde(default)]
    foreground: bool,
    answer: Option<Answer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answer {
    review: String,
    ordinal: usize,
    confirmed: bool,
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::StaleRevision,
        false,
        "orch.error.acpUnsynchronized",
    )
}

struct Session {
    owner: Weak<OrchestrationService>,
    actor: Weak<AcpActor>,
    claim: ClaimedDispatch,
    lease: PathBuf,
    agent: String,
    vault: u64,
    session: String,
    prompt: u64,
    foreground: bool,
}

impl Session {
    async fn active(
        owner: &Arc<OrchestrationService>,
        runtime: &OrchestrationSupervisor,
        window: &str,
        request: &Request,
    ) -> Result<(Arc<Self>, Arc<AcpActor>)> {
        let vault = owner.capture_request_epoch(COMMAND)?;
        if window != "main"
            || !owner.is_primary_writer()
            || request.generation != owner.generation()
        {
            return Err(stale());
        }
        if !runtime.managed || !Arc::ptr_eq(&runtime.service, owner) {
            return Err(stale());
        }
        let workers = runtime.workers.lock().await;
        let worker = workers.get(&request.dispatch_id).ok_or_else(stale)?;
        let WorkerActor::Acp(actor) = &worker.actor else {
            return Err(stale());
        };
        if worker.pending_resume.is_some()
            || actor.is_offline_text()
            || !acp_peer::requested(&worker.agent_id)
            || worker.claim.task_id != request.task_id
            || worker.claim.dispatch_id != request.dispatch_id
        {
            return Err(stale());
        }
        let state = actor.shared.lock().map_err(|_| stale())?;
        let session = state.session_id.clone().ok_or_else(stale)?;
        let prompt = state.active_prompt.ok_or_else(stale)?;
        if !worker.event_cursor.controls(
            actor.attempt_epoch,
            actor.context_generation,
            &session,
            &format!("acp-{prompt}"),
        ) {
            return Err(stale());
        }
        Ok((
            Arc::new(Self {
                owner: Arc::downgrade(owner),
                actor: Arc::downgrade(actor),
                claim: worker.claim.clone(),
                agent: worker.agent_id.clone(),
                vault,
                session,
                prompt,
                foreground: request.foreground,
                lease: worker
                    .lease_file
                    .as_deref()
                    .ok_or_else(stale)?
                    .to_path_buf(),
            }),
            actor.clone(),
        ))
    }

    fn binding(
        &self,
        owner: &OrchestrationService,
        store: &OrchestrationStore,
        queued: Option<&str>,
    ) -> Result<String> {
        if !std::ptr::eq(self.owner.as_ptr(), owner)
            || !owner.is_primary_writer()
            || owner.vault_epoch() != self.vault
            || owner.is_vault_locked()
            || store.generation() != owner.generation()
        {
            return Err(stale());
        }
        let c = &self.claim;
        let now = now_ms();
        let token = worker_authority::lease_token(&self.lease)?;
        let principal = owner.leases.verify(
            token.trim(),
            owner.generation(),
            owner.instance_id(),
            "cli",
            Some(c.epoch as u64),
            now,
        )?;
        let caller = authority::resolve_bound_caller(store, &principal)?;
        if caller.run_id != c.run_id
            || caller.task_id != c.task_id
            || caller.dispatch_id != c.dispatch_id
            || principal.epoch != Some(c.epoch as u64)
            || principal.subject != format!("{}:{}", caller.task_role, c.task_id)
        {
            return Err(stale());
        }
        if self.foreground
            && !store.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, queued)?
        {
            return Err(stale());
        }
        let foreground = if self.foreground {
            "running"
        } else {
            "waiting_background"
        };
        let revision: i64 = store
            .conn
            .query_row(
                "SELECT t.revision FROM tasks t
             JOIN dispatches d ON t.active_dispatch_id=d.id AND t.id=d.task_id
             JOIN sessions s ON s.dispatch_id=d.id AND s.context_generation=d.epoch
             WHERE t.id=?1 AND d.id=?2 AND d.epoch=?3 AND t.agent_id=?4 AND d.agent_id=t.agent_id
              AND t.state='running' AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
              AND s.provider='acp' AND s.foreground_state=?6 AND s.liveness='live'
              AND s.native_session_ref=?5 AND s.id='sess-'||d.id",
                params![
                    c.task_id,
                    c.dispatch_id,
                    c.epoch,
                    self.agent,
                    self.session,
                    foreground
                ],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        let grant = grant_lineage::dispatch_binding(store, &c.run_id, &c.dispatch_id, now)?;
        let actor = self.actor.upgrade().ok_or_else(stale)?;
        let pin = actor.peer_pin.as_ref().ok_or_else(stale)?;
        if actor.stopped.load(Ordering::Acquire) || *pin != acp_peer::Pin::configured()? {
            return Err(stale());
        }
        acp_peer::check_claim(store, &c.task_id, &self.agent)?;
        let history = if pin.background_history_resume() && !self.foreground {
            let archived = actor
                .shared
                .lock()
                .map_err(|_| stale())?
                .v2
                .recovered_history();
            store.verify_background_history(c, archived)?
        } else if pin.background_tree_resume() && !self.foreground {
            let summary = actor
                .shared
                .lock()
                .map_err(|_| stale())?
                .v2
                .recovered_tree();
            store.verify_background_tree(c, summary)?
        } else {
            None
        };
        let mut digest = Sha256::new();
        digest.update(
            json!([
                "acp.control.v1",
                owner.generation(),
                owner.instance_id(),
                self.vault,
                c.run_id,
                c.task_id,
                c.dispatch_id,
                c.epoch,
                revision,
                grant,
                self.session,
                self.prompt,
                foreground,
                pin.binding(),
                hex::encode(Sha256::digest(token.as_bytes()))
            ])
            .to_string(),
        );
        if let Some(seq) = history {
            digest.update(seq.to_le_bytes());
        }
        Ok(hex::encode(digest.finalize()))
    }

    fn validate(&self, state: &SharedAcp) -> Result<()> {
        if (self.foreground && !state.pending_permissions.is_empty())
            || state.session_id.as_deref() != Some(self.session.as_str())
            || state.active_prompt != Some(self.prompt)
            || !state
                .capabilities
                .as_ref()
                .is_some_and(|caps| caps.version == AcpProtocolVersion::V2)
        {
            return Err(stale());
        }
        Ok(())
    }

    fn audit(
        &self,
        store: &OrchestrationStore,
        selected: &Target,
        operation: &str,
        status: &str,
    ) -> Result<()> {
        store
            .append_event(
                Some(&self.claim.run_id),
                &self.claim.dispatch_id,
                self.claim.epoch,
                if self.foreground {
                    "dispatch.acp_interrupt"
                } else {
                    "dispatch.acp_cancel"
                },
                &json!({"operationId":operation,"kind":selected.kind(),
                "ordinal":selected.ordinal(),"status":status}),
                now_ms(),
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok(())
    }

    fn recheck(
        &self,
        selection: &Target,
        expected: &str,
        operation: &str,
        rpc: Option<u64>,
    ) -> Result<()> {
        let owner = self.owner.upgrade().ok_or_else(stale)?;
        let store = owner.store_guard()?;
        if self.binding(&owner, &store, Some(operation))? != expected {
            return Err(stale());
        }
        let actor = self.actor.upgrade().ok_or_else(stale)?;
        let state = actor.shared.lock().map_err(|_| stale())?;
        self.validate(&state)?;
        let _guard = owner.authority_guard(COMMAND, self.vault)?;
        if actor.stopped.load(Ordering::Acquire)
            || !selection.current(&state.v2, now_ms())
            || rpc.is_some_and(|id| !state.pending_rpc.contains_key(&id))
        {
            return Err(stale());
        }
        Ok(())
    }
}

enum Target {
    Background(v2::Selection),
    Foreground(v2::Interruption),
}
impl Target {
    fn kind(&self) -> &'static str {
        match self {
            Self::Background(v) => v.kind,
            Self::Foreground(_) => "foreground",
        }
    }
    fn ordinal(&self) -> usize {
        match self {
            Self::Background(v) => v.ordinal,
            Self::Foreground(_) => 1,
        }
    }
    fn frame(&self, session: &str) -> Value {
        match self {
            Self::Background(v) => json!({"jsonrpc":"2.0","method":v.method,"params":v.params}),
            Self::Foreground(_) => {
                json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}})
            }
        }
    }
    fn current(&self, state: &v2::State, now: i64) -> bool {
        match self {
            Self::Background(v) => state.current(v, now),
            Self::Foreground(v) => state.may_interrupt(v, now),
        }
    }
}

struct Permit {
    session: Arc<Session>,
    selection: Arc<Target>,
    binding: String,
    operation: String,
}

impl Permit {
    fn prepare(session: Arc<Session>, answer: &Answer) -> Result<Arc<Self>> {
        if !answer.confirmed || answer.ordinal == 0 || answer.review.len() != 36 {
            return Err(stale());
        }
        let owner = session.owner.upgrade().ok_or_else(stale)?;
        let actor = session.actor.upgrade().ok_or_else(stale)?;
        let operation = uuid::Uuid::new_v4().to_string();
        owner.commit_admitted(COMMAND, session.vault, |s| {
            let binding = session.binding(&owner, s, None)?;
            let mut state = actor.shared.lock().map_err(|_| stale())?;
            session.validate(&state)?;
            let selected = if session.foreground {
                if answer.ordinal != 1 {
                    return Err(stale());
                }
                Target::Foreground(state.v2.interrupt(&answer.review, &binding, now_ms())?)
            } else {
                Target::Background(state.v2.select(
                    &answer.review,
                    answer.ordinal,
                    &binding,
                    now_ms(),
                )?)
            };
            session.audit(s, &selected, &operation, "requested")?;
            Ok(Arc::new(Self {
                session,
                operation,
                binding,
                selection: Arc::new(selected),
            }))
        })
    }

    async fn deliver(self: &Arc<Self>, actor: &AcpActor) -> Result<&'static str> {
        let selection = &self.selection;
        // A session cancellation is a notification. Only a tool or
        // terminal has a correlated RPC result.
        let mut payload = selection.frame(&self.session.session);
        let mut response = None;
        let mut rpc = None;
        if payload["method"] != "session/cancel" {
            let id = actor.next_id.fetch_add(1, Ordering::AcqRel);
            let (tx, rx) = oneshot::channel();
            let mut state = actor.shared.lock().map_err(|_| stale())?;
            state.pending_rpc.insert(id, tx);
            payload["id"] = json!(id);
            response = Some((id, rx));
            rpc = Some(id);
        }
        let (sent, received) = oneshot::channel();
        let permit = self.clone();
        let live = Arc::new(AtomicBool::new(true));
        let queued = live.clone();
        // Dropping an IPC future while the writer is busy must not leave
        // an armed command in its queue.
        struct Disarm<'a> {
            live: Arc<AtomicBool>,
            actor: &'a AcpActor,
            rpc: Option<u64>,
        }
        impl Drop for Disarm<'_> {
            fn drop(&mut self) {
                self.live.store(false, Ordering::Release);
                if let Some(id) = self.rpc
                    && let Ok(mut state) = self.actor.shared.lock()
                {
                    state.pending_rpc.remove(&id);
                }
            }
        }
        let _disarm = Disarm {
            live: live.clone(),
            actor,
            rpc,
        };
        let frame = AcpWrite {
            check: None,
            payload: payload.to_string(),
            admitted: Some(Box::new(move || {
                queued.load(Ordering::Acquire)
                    && permit
                        .session
                        .recheck(&permit.selection, &permit.binding, &permit.operation, rpc)
                        .is_ok()
                    && queued.swap(false, Ordering::AcqRel)
            })),
            flushed: Some(sent),
        };
        let flushed = actor.writer_tx.send(frame).is_ok()
            && matches!(
                timeout(Duration::from_secs(5), received).await,
                Ok(Ok(true))
            );
        live.store(false, Ordering::Release);
        if !flushed {
            return Ok("unconfirmed");
        }
        match response {
            Some((id, rx)) => {
                let accepted = actor
                    .wait_rpc(id, rx, 10)
                    .await
                    .is_ok_and(|result| result.as_object().is_some_and(|obj| obj.is_empty()));
                Ok(if accepted { "accepted" } else { "unconfirmed" })
            }
            None => Ok("sent"),
        }
    }
}

pub(crate) async fn execute(
    client: &OrchestrationClient,
    window: &str,
    request: Request,
) -> Result<Value> {
    let runtime = client.active_supervisor().ok_or_else(stale)?;
    execute_live(client.service(), &runtime, window, request).await
}

async fn execute_live(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: Request,
) -> Result<Value> {
    let (session, actor) = Session::active(owner, runtime, window, &request).await?;
    let mut view = if let Some(answer) = request.answer {
        let permit = Permit::prepare(session.clone(), &answer)?;
        let status = permit.deliver(&actor).await.unwrap_or("unconfirmed");
        owner.commit(|store| session.audit(store, &permit.selection, &permit.operation, status))?;
        json!({"status":status,"operationId":permit.operation,"review":answer.review,"kind":permit.selection.kind(),"ordinal":answer.ordinal})
    } else {
        let store = owner.store_guard()?;
        let binding = session.binding(owner, &store, None)?;
        let mut state = actor.shared.lock().map_err(|_| stale())?;
        session.validate(&state)?;
        if request.foreground {
            state.v2.inspect_interrupt(binding, now_ms())?
        } else {
            state.v2.inspect(binding, now_ms())?
        }
    };
    let _gate = owner.authority_guard(COMMAND, session.vault)?;
    view["generation"] = json!(request.generation);
    view["taskId"] = json!(request.task_id);
    view["dispatchId"] = json!(request.dispatch_id);
    Ok(view)
}

#[cfg(test)]
#[path = "acp_control_hosted.rs"]
mod hosted;

#[cfg(test)]
#[path = "acp_reconnect_hosted.rs"]
mod reconnect_hosted;
