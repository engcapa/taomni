//! Production continuous background supervisor loop wired into `ApplicationRuntime::try_start`
//! (R3-07, R3-08, CR-02, CR-05 / TASK-01, TASK-05, TASK-09a).
//!
//! - Uses an explicit `CancellationToken` for every worker event pump so shutdown deterministically
//!   aborts/joins all pumps within bounded time (never deadlocking on Actor-held broadcast senders!).
//! - Logs/handles pump & approval relay errors instead of silently discarding them.
//! - Filters wake events so `budget.blocked` NEVER triggers a self-feeding claim/WAL storm!

use super::service::OrchestrationService;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub struct RuntimeSupervisorHandle {
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    runtime: std::sync::Weak<OrchestrationSupervisor>,
    stop: Arc<AtomicBool>,
    wake: Arc<Notify>,
    cancel: CancellationToken,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl RuntimeSupervisorHandle {
    pub fn start(
        service: Arc<OrchestrationService>,
        config: SupervisorConfig,
        codex_binary: Option<String>,
        acp_binary: Option<String>,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Notify::new());
        let cancel = CancellationToken::new();
        let stop_bg = stop.clone();
        let wake_bg = wake.clone();
        let cancel_bg = cancel.clone();
        let supervisor = Arc::new(
            OrchestrationSupervisor::new(service.clone(), config)
                .with_provider_binaries(codex_binary, acp_binary),
        );

        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        let runtime = Arc::downgrade(&supervisor);
        let handle = std::thread::Builder::new()
            .name("fleet-supervisor".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::error!(error = %e, "Failed to build orchestration supervisor runtime");
                        return;
                    }
                };
                rt.block_on(run_supervisor_loop(
                    service, supervisor, stop_bg, wake_bg, cancel_bg,
                ));
            })
            .map_err(|e| format!("failed to spawn fleet supervisor thread: {e}"))?;

        Ok(Self {
            #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
            runtime,
            stop,
            wake,
            cancel,
            thread: Mutex::new(Some(handle)),
        })
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(super) fn current(&self) -> Option<Arc<OrchestrationSupervisor>> {
        if self.stop.load(Ordering::Acquire) || self.cancel.is_cancelled() {
            return None;
        }
        self.runtime.upgrade()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.cancel.cancel();
        self.wake.notify_waiters();
        if let Ok(mut guard) = self.thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for RuntimeSupervisorHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn event_may_unblock_claims(event_type: &str) -> bool {
    matches!(
        event_type,
        "run.approved"
            | "task.created"
            | "task.ready"
            | "task.retried"
            | "question.answered"
            | "dispatch.settled"
            | "dispatch.resumed"
            | "gate.resolved"
            | "budget.updated"
            | "budget.turn_updated"
            | "race.created"
            | "run.created"
    )
}

async fn run_supervisor_loop(
    service: Arc<OrchestrationService>,
    supervisor: Arc<OrchestrationSupervisor>,
    stop: Arc<AtomicBool>,
    wake: Arc<Notify>,
    cancel: CancellationToken,
) {
    let mut events_rx = service.event_receiver();
    let lease_monitor = tokio::spawn(supervisor.clone().monitor_leases(cancel.child_token()));
    #[cfg(target_os = "linux")]
    let resident = super::supervisor::resident::watch::Monitor::start(
        supervisor.clone(),
        cancel.child_token(),
    );
    let mut sweep = tokio::time::interval(Duration::from_millis(80));
    sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pump_handles: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let mut should_claim = true;

    while !stop.load(Ordering::Acquire) && !service.is_frozen() {
        if supervisor.managed && lease_monitor.is_finished() {
            service.shutdown();
            break;
        }
        #[cfg(target_os = "linux")]
        if resident.finished() {
            service.shutdown();
            break;
        }
        pump_handles.retain(|h| !h.is_finished());
        drain_stopping_workers(&service, &supervisor).await;
        if service.is_frozen() {
            break;
        }
        if should_claim {
            drain_claims(&supervisor, &cancel, &mut pump_handles).await;
            should_claim = false;
        }

        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = wake.notified() => {
                should_claim = true;
            }
            _ = sweep.tick() => {
                should_claim = true;
            }
            ev = events_rx.recv() => {
                #[cfg(target_os = "linux")]
                if matches!(&ev,Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) {
                    // Tokio keeps this receiver at its oldest remaining
                    // event. Reconcile the gap without dropping other work.
                    resident.lagged();
                }
                if let Ok(event) = ev {
                    match event.event_type.as_str() {
                        "approval.decided" => {
                            let appr_id = event.projection.get("approvalId").and_then(|v| v.as_str());
                            let decision = event.projection.get("decision").and_then(|v| v.as_str());
                            if let (Some(aid), Some(dec)) = (appr_id, decision) {
                                if let Some(did) = supervisor.dispatch_id_for_approval(aid).await {
                                    let allow = matches!(dec,"allow"|"allowed");
                                    if let Err(err) = supervisor.relay_approval_decision(&did, aid, allow).await {
                                        tracing::warn!(dispatch_id = %did, approval_id = %aid, key = %err.message_key, "Failed to relay approval decision");
                                    }
                                }
                            }
                        }
                        "dispatch.stopping" => {
                            if let Some(did) = event.projection.get("dispatchId").and_then(|v| v.as_str()) {
                                if let Err(err) = supervisor.stop_and_settle(did).await {
                                    tracing::warn!(dispatch_id = %did, key = %err.message_key, "stop_and_settle failed on dispatch.stopping");
                                }
                                should_claim = true;
                            }
                        }
                        "task.cancel_requested" => {
                            if let Some(did) = event.projection.get("activeDispatchId").and_then(|v| v.as_str()) {
                                if let Err(err) = supervisor.stop_and_settle(did).await {
                                    tracing::warn!(dispatch_id = %did, key = %err.message_key, "stop_and_settle failed on cancel");
                                }
                                should_claim = true;
                            }
                        }
                        // R3-08: Never re-trigger claim loops on `budget.blocked`!
                        "budget.blocked" => {}
                        other if event_may_unblock_claims(other) => {
                            should_claim = true;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    // R3-07: Cancel all worker pumps first, stop all actors & process trees, then join pumps with bounded timeout!
    cancel.cancel();
    #[cfg(target_os = "linux")]
    if resident.join().await.is_err() {
        service.shutdown();
    }
    if lease_monitor.await.is_err() {
        service.shutdown();
    }
    supervisor.shutdown_all().await;
    for handle in pump_handles {
        if tokio::time::timeout(Duration::from_millis(500), handle)
            .await
            .is_err()
        {
            tracing::warn!("Timed out waiting for worker event pump exit during shutdown");
        }
    }
}

async fn drain_claims(
    supervisor: &Arc<OrchestrationSupervisor>,
    cancel: &CancellationToken,
    pump_handles: &mut Vec<tokio::task::JoinHandle<()>>,
) {
    loop {
        #[cfg(target_os = "linux")]
        if cancel.is_cancelled() {
            break;
        }
        let launch = supervisor.tick_claim_and_launch();
        #[cfg(target_os = "linux")]
        let launch = super::launch_admission::with_supervisor_stop(cancel, launch);
        match launch.await {
            Ok(Some(claim)) => {
                if let Some(handle) =
                    spawn_worker_pump(supervisor.clone(), claim.dispatch_id, cancel.child_token())
                        .await
                {
                    pump_handles.push(handle);
                }
            }
            Ok(None) => break,
            Err(err) => {
                tracing::debug!(code = ?err.code, key = %err.message_key, "Supervisor claim tick returned error");
                break;
            }
        }
    }
}

async fn drain_stopping_workers(
    service: &Arc<OrchestrationService>,
    supervisor: &Arc<OrchestrationSupervisor>,
) {
    if let Err(err) = service.commit(|s| {
        let now = super::store::now_ms();
        s.reconcile_invalid_dispatch_authority(now)?;
        s.reconcile_detached_stopping_dispatches(now)
    }) {
        // Failure to check/persist revocation is not proof of authority.
        // Freezing admission leads directly to bounded shutdown of all actors.
        tracing::error!(key = %err.message_key, "Failed to reconcile live dispatch authorization");
        service.shutdown();
        return;
    }
    let active_ids = supervisor.active_dispatch_ids().await;
    for did in active_ids {
        let state = service.with_store(|s| {
            s.conn
                .query_row("SELECT state FROM dispatches WHERE id = ?1", [&did], |r| {
                    r.get(0)
                })
                .map_err(|e| e.to_string())
        });
        let state: String = match state {
            Ok(state) => state,
            Err(err) => {
                tracing::error!(dispatch_id = %did, error = %err, "Cannot verify owned dispatch state");
                service.shutdown();
                return;
            }
        };
        if matches!(state.as_str(), "stopping" | "fenced") {
            if let Err(err) = supervisor.stop_and_settle(&did).await {
                tracing::warn!(dispatch_id = %did, key = %err.message_key, "drain_stopping_workers stop_and_settle failed");
                service.shutdown();
                return;
            }
        }
    }
}

pub(super) async fn spawn_worker_pump(
    supervisor: Arc<OrchestrationSupervisor>,
    dispatch_id: String,
    cancel: CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    let (actor, agent_id, mut rx) = supervisor.take_unpumped_worker(&dispatch_id).await?;
    #[cfg(target_os = "linux")]
    let mut actor = actor;
    Some(tokio::spawn(async move {
        // Managed Codex and Claude subscribers precede prompt submission.
        // A queued PromptAccepted must establish the native thread and turn link
        // before a fast permission can enter the supervisor's store.
        let ordered = cfg!(target_os = "linux")
            && supervisor.managed
            && matches!(
                &actor,
                super::supervisor_actors::WorkerActor::Codex(_)
                    | super::supervisor_actors::WorkerActor::Claude(_)
            );
        if !ordered && !actor.pending_permissions().is_empty() {
            if let Err(err) = supervisor
                .sync_pending_permissions(&dispatch_id, "main")
                .await
            {
                tracing::warn!(dispatch_id = %dispatch_id, key = %err.message_key, "Initial pending permission sync failed");
                if supervisor.owns_actor(&dispatch_id, &actor).await {
                    let _ = supervisor
                        .handle_abnormal_disconnect(
                            &dispatch_id,
                            "provider_permission_not_durable",
                            Some(&actor),
                        )
                        .await;
                }
                return;
            }
        }
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                res = rx.recv() => {
                    match res {
                        Ok(env) => {
                            if !supervisor.owns_actor(&dispatch_id, &actor).await { break; }
                            #[cfg(target_os="linux")]
                            if matches!(&env.event,super::adapters::AdapterEvent::Disconnected{reason} if reason=="acp_transport_closed"){
                                let reattached=tokio::select!{
                                    biased;
                                    _=cancel.cancelled()=>break,
                                    link=super::acp_actor::reconnect::try_reconnect(
                                        &supervisor,&dispatch_id,&actor,&env,
                                    )=>link,
                                };
                                if let Some((replacement,events))=reattached{
                                    actor=replacement;
                                    rx=events;
                                    continue;
                                }
                            }
                            match supervisor
                                .handle_actor_event(&dispatch_id, &agent_id, &actor, env, "main")
                                .await
                            {
                                Ok((_, Some(_))) => break,
                                Ok((_, None)) => {}
                                Err(err) => {
                                    tracing::warn!(dispatch_id = %dispatch_id, key = %err.message_key, "handle_actor_event returned error");
                                    if supervisor.owns_actor(&dispatch_id,&actor).await {
                                        let _ = supervisor.handle_abnormal_disconnect(&dispatch_id, "provider_event_not_durable", Some(&actor)).await;
                                    }
                                    break;
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            if supervisor.owns_actor(&dispatch_id, &actor).await {
                                let _ = supervisor.handle_abnormal_disconnect(&dispatch_id, "provider_event_gap", Some(&actor)).await;
                            }
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    }))
}
