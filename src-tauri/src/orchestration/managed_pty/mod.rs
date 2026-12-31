//! Human-reviewed PTY with a separate decision for each line. The child has no host IPC,
//! credential, network or persistent HOME. Only the supervisor owns the PTY.
use super::{
    actor_io::ProcessExitProof,
    actor_process::ActorProcess,
    adapters::{AdapterEvent, AdapterEventEnvelope},
    contract::OrchestrationError,
    launch_admission,
    pty_catalog::{self, denied},
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Mutex as AsyncMutex, broadcast};
use tokio_util::sync::CancellationToken;

mod access;
pub(in crate::orchestration) mod exit_record;
mod images;
mod input;
pub(super) use input::ApprovedInput;
mod program;
mod review;
pub(crate) use program::{Decision, decide};
mod screen;
mod terminal;
#[cfg(test)]
mod tests;
mod viewport;
pub(crate) use review::{Request, execute};
pub(crate) const COMMAND: &str = "orchestration_pty_review";
type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Default)]
pub(super) struct Sessions {
    active: Mutex<HashMap<String, Weak<Session>>>,
    checking: Mutex<()>,
}

impl Sessions {
    fn register(&self, session: &Arc<Session>) -> Result<()> {
        let mut sessions = self.active.lock().map_err(|_| denied())?;
        sessions.retain(|_, session| session.strong_count() > 0);
        if sessions.len() >= 5 || sessions.contains_key(&session.dispatch) {
            return Err(denied());
        }
        sessions.insert(session.dispatch.clone(), Arc::downgrade(session));
        Ok(())
    }
    fn resolve(&self, dispatch: &str) -> Result<Arc<Session>> {
        self.active
            .lock()
            .map_err(|_| denied())?
            .get(dispatch)
            .and_then(Weak::upgrade)
            .ok_or_else(denied)
    }
    pub(super) fn revoke(&self) {
        if let Ok(mut sessions) = self.active.lock() {
            for (_, weak) in sessions.drain() {
                if let Some(session) = weak.upgrade() {
                    session.cancel();
                }
            }
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Delivery {
    #[default]
    Waiting,
    Sending,
    Written,
    Unknown,
}

#[derive(Default)]
struct Panel {
    master: Option<Box<dyn terminal::Endpoint>>,
    screen: screen::Screen,
    delivery: Delivery,
    confirmed: Vec<(String, String)>,
    anchor: Option<screen::Anchor>,
    exit: Option<i32>,
    ticket: Option<review::Ticket>,
    capture: Option<review::capture::Cursor>,
}

impl Panel {
    fn read(&mut self) -> Result<bool> {
        let Some(master) = &self.master else {
            return Ok(false);
        };
        match master.drain_into(&mut self.screen)? {
            terminal::ReadStatus::Current => Ok(true),
            terminal::ReadStatus::Pending => Ok(false),
            terminal::ReadStatus::Eof => {
                self.master.take();
                Ok(false)
            }
        }
    }
}

struct Session {
    service: Weak<OrchestrationService>,
    vault: u64,
    dispatch: String,
    run: String,
    task: String,
    epoch: i64,
    agent: String,
    lease: PathBuf,
    preset: pty_catalog::Preset,
    grant: String,
    id: String,
    panel: Mutex<Panel>,
    stop: CancellationToken,
    retiring: AtomicBool,
}

impl Session {
    fn cancel(&self) {
        self.stop.cancel();
        if let Ok(mut panel) = self.panel.lock() {
            panel.ticket = None;
            panel.capture = None;
            panel.master.take();
            panel.screen.clear();
        }
    }

    fn watch(&self) -> Result<()> {
        let owner = self.service.upgrade().ok_or_else(denied)?;
        let store = owner.store_guard()?;
        self.access(&owner, &store).map(|_| ())
    }
}

pub(crate) struct Actor {
    session: Arc<Session>,
    events: broadcast::Sender<AdapterEventEnvelope>,
    process: Arc<AsyncMutex<ActorProcess>>,
}

type Receiver = broadcast::Receiver<AdapterEventEnvelope>;

impl Actor {
    pub(super) async fn start(
        claim: &ClaimedDispatch,
        agent: &str,
        root: &Path,
        base: &Path,
        env: &[(String, String)],
    ) -> Result<(Arc<Self>, Receiver)> {
        let get = |key: &str| {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, s)| s.as_str())
                .ok_or_else(denied)
        };
        if claim.epoch != 1
            || get("TAOMNI_MANAGED_PROVIDER")? != "1"
            || get("TAOMNI_TASK_ID")? != claim.task_id
            || get("TAOMNI_AGENT_ID")? != agent
            || get("TAOMNI_DISPATCH_ID")? != claim.dispatch_id
            || get("TAOMNI_RUN_ID")? != claim.run_id
            || get("TAOMNI_PROVIDER_RESUME").is_ok()
        {
            return Err(denied());
        }
        let (service, vault) = launch_admission::model_owner()?;
        let owner = service.upgrade().ok_or_else(denied)?;
        let profile = owner.data_dir().ok_or_else(denied)?;
        if !owner.is_primary_writer() || Path::new(get("TAOMNI_PROFILE_DIR")?) != profile {
            return Err(denied());
        }
        let lease = PathBuf::from(get("TAOMNI_LEASE_FILE")?);
        if root.starts_with(base.join(".leases"))
            || base.join(".leases").starts_with(root)
            || lease
                != base
                    .join(".leases")
                    .join(&claim.dispatch_id)
                    .join(format!("{}.lease", claim.dispatch_id))
        {
            return Err(denied());
        }
        let cli = Path::new(get("TAOMNI_CLI_BIN")?);
        let preset = pty_catalog::target(agent)?;
        if !images::eligible(cli, &preset, root, profile) {
            return Err(denied());
        }
        let grant_at_launch = || {
            let store = owner.store_guard()?;
            pty_catalog::check(&store, &claim.task_id, agent)?;
            super::grant_lineage::dispatch_binding(
                &store,
                &claim.run_id,
                &claim.dispatch_id,
                now_ms(),
            )
        };
        let grant = grant_at_launch()?;
        let programs = images::Programs::prepare(cli, &preset, service.clone(), vault).await?;
        if !images::eligible(cli, &preset, root, profile) || grant_at_launch()? != grant {
            return Err(denied());
        }
        let (master, slave) = terminal::pair()?;
        let (mut command, sources) = terminal::command(&preset, programs, root, slave)?;
        let screen = screen::Screen::for_session(preset.capture());
        let session = Arc::new(Session {
            service,
            vault,
            dispatch: claim.dispatch_id.clone(),
            run: claim.run_id.clone(),
            task: claim.task_id.clone(),
            epoch: claim.epoch,
            agent: agent.into(),
            lease,
            preset,
            grant,
            id: uuid::Uuid::new_v4().to_string(),
            panel: Mutex::new(Panel {
                master: Some(Box::new(master)),
                screen,
                ..Default::default()
            }),
            stop: CancellationToken::new(),
            retiring: AtomicBool::new(false),
        });
        if !sources.current(cli, &session.preset)
            || pty_catalog::target(agent)?.binding() != session.preset.binding()
        {
            return Err(denied());
        }
        {
            let _guard = owner.authority_guard(COMMAND, vault)?;
            owner.pty_sessions.register(&session)?;
        }
        let process = ActorProcess::spawn(&mut command, env).map_err(|_| denied())?;
        drop(command);
        let process = Arc::new(AsyncMutex::new(process));
        let (events, rx) = broadcast::channel(8);
        tokio::spawn(monitor(session.clone(), process.clone(), events.clone()));
        Ok((
            Arc::new(Self {
                session,
                events,
                process,
            }),
            rx,
        ))
    }

    pub(super) fn transport_live(&self) -> bool {
        !self.session.retiring.load(Ordering::Acquire)
            && !self.session.stop.is_cancelled()
            && self
                .process
                .try_lock()
                .is_ok_and(|mut p| p.try_wait().is_ok_and(|s| s.is_none()))
    }

    pub(super) fn authority_live(&self) -> bool {
        self.session.watch().is_ok()
    }

    pub(super) fn subscribe(&self) -> Receiver {
        self.events.subscribe()
    }
    pub(super) async fn stop(&self) -> ProcessExitProof {
        self.session.retiring.store(true, Ordering::Release);
        self.session.cancel();
        self.process.lock().await.stop().await
    }
}

impl Drop for Actor {
    fn drop(&mut self) {
        self.session.retiring.store(true, Ordering::Release);
        self.session.cancel();
    }
}

async fn monitor(
    session: Arc<Session>,
    process: Arc<AsyncMutex<ActorProcess>>,
    events: broadcast::Sender<AdapterEventEnvelope>,
) {
    if follow(&session, &process).await.is_err() {
        session.cancel();
        if !session.retiring.load(Ordering::Acquire) {
            let _ = events.send(AdapterEventEnvelope {
                attempt_epoch: session.epoch as u64,
                context_generation: session.epoch as u64,
                session_ref: session.id.clone(),
                turn_ref: None,
                source_seq: 1,
                event: AdapterEvent::Disconnected {
                    reason: "pty_review_unavailable".into(),
                },
            });
        }
    }
}

async fn follow(session: &Arc<Session>, process: &AsyncMutex<ActorProcess>) -> Result<()> {
    let started = tokio::time::Instant::now();
    let mut check = started + Duration::from_secs(2);
    let mut finished = false;
    loop {
        tokio::select! {
            _=session.stop.cancelled()=>return Err(denied()),
            _=tokio::time::sleep(Duration::from_millis(40))=>{},
        }
        let now = tokio::time::Instant::now();
        if now.duration_since(started) > Duration::from_secs(900) {
            return Err(denied());
        }
        if now >= check {
            let guard = session.clone();
            tokio::task::spawn_blocking(move || guard.watch())
                .await
                .map_err(|_| denied())??;
            check = now + Duration::from_millis(500);
        }
        if finished {
            continue;
        }
        session.panel.lock().map_err(|_| denied())?.read()?;
        let mut child = process.lock().await;
        if child.try_wait().map_err(|_| denied())?.is_some() {
            let proof = child.stop().await;
            if !proof.confirmed_exited {
                return Err(denied());
            }
            drop(child);
            {
                let mut panel = session.panel.lock().map_err(|_| denied())?;
                // Drain a final bounded burst after confirmed namespace exit.
                for _ in 0..4 {
                    if panel.master.is_none() || panel.read()? {
                        break;
                    }
                }
                if panel.master.is_some() || panel.delivery == Delivery::Sending {
                    // A final input receipt or EOF may still be in flight.
                    continue;
                }
            }
            let held = session.clone();
            finished = tokio::task::spawn_blocking(move || exit_record::publish(&held, proof))
                .await
                .map_err(|_| denied())??;
        }
    }
}
