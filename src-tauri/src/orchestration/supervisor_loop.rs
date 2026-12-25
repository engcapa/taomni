//! Production continuous background supervisor loop wired into `ApplicationRuntime::try_start`
//! (CR-02, CR-05 / TASK-01, TASK-05, TASK-09a).
//!
//! Runs on a dedicated Tokio runtime thread so both Desktop and Headless/Windowless startups
//! automatically claim eligible tasks, launch actors, bridge native permissions to SQLite
//! approvals, relay decisions back to actors, deliver answers on resume, preserve artifacts,
//! settle tasks/runs, and shut down cleanly without any manual test pumping.

use super::service::OrchestrationService;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::Notify;

pub struct RuntimeSupervisorHandle {
    stop: Arc<AtomicBool>,
    wake: Arc<Notify>,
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
        let stop_bg = stop.clone();
        let wake_bg = wake.clone();
        let supervisor = Arc::new(
            OrchestrationSupervisor::new(service.clone(), config)
                .with_provider_binaries(codex_binary, acp_binary),
        );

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
                rt.block_on(run_supervisor_loop(service, supervisor, stop_bg, wake_bg));
            })
            .map_err(|e| format!("failed to spawn fleet supervisor thread: {e}"))?;

        Ok(Self {
            stop,
            wake,
            thread: Mutex::new(Some(handle)),
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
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

async fn run_supervisor_loop(
    service: Arc<OrchestrationService>,
    supervisor: Arc<OrchestrationSupervisor>,
    stop: Arc<AtomicBool>,
    wake: Arc<Notify>,
) {
    let mut events_rx = service.event_receiver();
    let mut sweep = tokio::time::interval(Duration::from_millis(80));
    sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    while !stop.load(Ordering::Acquire) && !service.is_frozen() {
        drain_claims(&supervisor).await;
        drain_stopping_workers(&service, &supervisor).await;

        tokio::select! {
            _ = wake.notified() => {}
            _ = sweep.tick() => {}
            ev = events_rx.recv() => {
                if let Ok(event) = ev {
                    match event.event_type.as_str() {
                        "approval.decided" => {
                            let appr_id = event.projection.get("approvalId").and_then(|v| v.as_str());
                            let decision = event.projection.get("decision").and_then(|v| v.as_str());
                            if let (Some(aid), Some(dec)) = (appr_id, decision) {
                                if let Some(did) = supervisor.dispatch_id_for_approval(aid).await {
                                    let allow = dec == "allow";
                                    let _ = supervisor.relay_approval_decision(&did, aid, allow).await;
                                }
                            }
                        }
                        "dispatch.stopping" => {
                            if let Some(did) = event.projection.get("dispatchId").and_then(|v| v.as_str()) {
                                let _ = supervisor.stop_and_settle(did).await;
                            }
                        }
                        "task.cancel_requested" => {
                            if let Some(did) = event.projection.get("activeDispatchId").and_then(|v| v.as_str()) {
                                let _ = supervisor.stop_and_settle(did).await;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    supervisor.shutdown_all().await;
}

async fn drain_claims(supervisor: &Arc<OrchestrationSupervisor>) {
    loop {
        match supervisor.tick_claim_and_launch().await {
            Ok(Some(claim)) => {
                spawn_worker_pump(supervisor.clone(), claim.dispatch_id).await;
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
    let active_ids = supervisor.active_dispatch_ids().await;
    for did in active_ids {
        let state: String = service
            .with_store(|s| {
                s.conn
                    .query_row("SELECT state FROM dispatches WHERE id = ?1", [&did], |r| {
                        r.get(0)
                    })
                    .map_err(|e| e.to_string())
            })
            .unwrap_or_default();
        if state == "stopping" {
            let _ = supervisor.stop_and_settle(&did).await;
        }
    }
}

async fn spawn_worker_pump(supervisor: Arc<OrchestrationSupervisor>, dispatch_id: String) {
    let Some((actor, agent_id)) = supervisor.take_unpumped_worker(&dispatch_id).await else {
        return;
    };
    let mut rx = actor.subscribe();
    tokio::spawn(async move {
        // Also flush any permission that may have arrived before subscribing.
        if !actor.pending_permissions().is_empty() {
            let _ = supervisor
                .sync_pending_permissions(&dispatch_id, "main")
                .await;
        }
        loop {
            match rx.recv().await {
                Ok(env) => {
                    let _ = supervisor
                        .handle_actor_event(&dispatch_id, &agent_id, &actor, env, "main")
                        .await;
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if !actor.pending_permissions().is_empty() {
                        let _ = supervisor
                            .sync_pending_permissions(&dispatch_id, "main")
                            .await;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}
