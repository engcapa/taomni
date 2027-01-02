//! One Vault epoch per supervisor tick. The task-local scope covers inline
//! adapter calls, never the long-lived reader/writer or shutdown tasks.
use super::{
    contract::{OrchestrationError, PrincipalRole},
    ipc::ProxyLease,
    resume_enqueue::ResumeEnqueue,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::now_ms,
    supervisor::OrchestrationSupervisor,
};
use std::{cell::Cell, sync::Arc};

#[cfg(target_os = "linux")]
#[path = "provider_isolation.rs"]
mod isolation;

pub(super) const COMMAND: &str = "supervisor.launch";

#[cfg(target_os = "linux")]
tokio::task_local! { static SUPERVISOR_STOP: tokio_util::sync::CancellationToken; }

// Keep polling the launch on shutdown so it can retire a claimed task and
// release its original reservations. Only the pending probe is cancelled.
#[cfg(target_os = "linux")]
pub(super) async fn with_supervisor_stop<F: Future>(
    stop: &tokio_util::sync::CancellationToken,
    launch: F,
) -> F::Output {
    SUPERVISOR_STOP.scope(stop.clone(), launch).await
}

impl OrchestrationSupervisor {
    pub(super) async fn issue_launch_lease(
        &self,
        claim: &ClaimedDispatch,
        role: &str,
        agent: &str,
        scope: &str,
        spec: &str,
    ) -> Result<ProxyLease, OrchestrationError> {
        #[cfg(target_os = "linux")]
        if self.managed {
            isolation::before_lease(self, claim, role, agent, scope, spec).await?;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (agent, scope, spec);
        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };
        issue(|| {
            self.service.leases.issue(
                format!("{role}:{}", claim.task_id),
                principal_role,
                self.service.generation(),
                self.service.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now_ms(),
            )
        })
    }
}

struct Admission {
    service: Arc<OrchestrationService>,
    epoch: u64,
    resume: Option<ResumeEnqueue>,
    spawn_attempted: Cell<bool>,
    submitted: Cell<bool>,
}

tokio::task_local! { static CURRENT: Admission; }

pub(super) async fn scope<F: Future>(
    service: Arc<OrchestrationService>,
    epoch: u64,
    launch: F,
) -> F::Output {
    claimed_scope(service, epoch, None, launch).await
}

/// Only the scheduling tick has the original resumed-claim witness. Other
/// scoped operations, including detached reconnect, retain their own guards.
pub(super) async fn claimed_scope<F: Future>(
    service: Arc<OrchestrationService>,
    epoch: u64,
    resume: Option<ResumeEnqueue>,
    launch: F,
) -> F::Output {
    CURRENT
        .scope(
            Admission {
                service,
                epoch,
                resume,
                spawn_attempted: Cell::new(false),
                submitted: Cell::new(false),
            },
            launch,
        )
        .await
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(super) fn model_owner()
-> Result<(std::sync::Weak<OrchestrationService>, u64), OrchestrationError> {
    CURRENT
        .try_with(|a| (Arc::downgrade(&a.service), a.epoch))
        .map_err(|_| super::provider_private::unavailable())
}

pub(super) fn unsubmitted() -> bool {
    CURRENT.try_with(|a| !a.submitted.get()).unwrap_or(false)
}

pub(super) fn before_spawn() -> bool {
    CURRENT
        .try_with(|a| !a.spawn_attempted.get())
        .unwrap_or(false)
}

// Never wait on a writer or an async operation while holding this guard.
pub(super) fn issue<T>(
    action: impl FnOnce() -> Result<T, OrchestrationError>,
) -> Result<T, OrchestrationError> {
    CURRENT.with(|a| {
        let _guard = a.service.authority_guard(COMMAND, a.epoch)?;
        action()
    })
}

// Standalone adapter clients have no supervisor tick. A scoped launch
// linearizes at native spawn and at successful enqueue, not at a later ACK.
pub(super) fn spawn<T>(action: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    if CURRENT.try_with(|_| ()).is_err() {
        return action();
    }
    CURRENT.with(|a| {
        let _guard = a.service.authority_guard(COMMAND, a.epoch).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.message_key)
        })?;
        a.spawn_attempted.set(true);
        action()
    })
}

pub(super) fn enqueue<T>(
    method: &str,
    action: impl FnOnce() -> Result<T, OrchestrationError>,
) -> Result<T, OrchestrationError> {
    // Shutdown may interrupt a turn even after Vault revocation.
    if matches!(
        method,
        "session/cancel" | "session/close" | "turn/interrupt"
    ) || CURRENT.try_with(|_| ()).is_err()
    {
        return action();
    }
    CURRENT.with(|a| {
        // Generic Codex/Claude resumed prompts are ordinary nonblocking
        // channel sends. Their last admission must share the writer boundary
        // with fencing. Acquire store before the Vault gate (as COMMIT does);
        // neither guard crosses an await or the later transport ACK.
        let resume = if matches!(method, "turn/start" | "user") {
            a.resume.as_ref()
        } else {
            None
        };
        let store = resume.map(|_| a.service.store_guard()).transpose()?;
        let _gate = a.service.authority_guard(COMMAND, a.epoch)?;
        if let (Some(proof), Some(store)) = (resume, store.as_deref()) {
            proof.verify(store, now_ms())?;
        }
        let value = action()?;
        if matches!(method, "turn/start" | "session/prompt" | "user") {
            a.submitted.set(true);
        }
        Ok(value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{
        contract::{CreateRunParams, CreateTaskParams},
        store::now_ms,
        supervisor::{OrchestrationSupervisor, SupervisorConfig},
    };
    #[tokio::test]
    async fn r48_locked_scheduler_cannot_claim_or_inherit_an_unlock() {
        let svc = Arc::new(OrchestrationService::open_in_memory("scheduler").unwrap());
        let scheduler = OrchestrationSupervisor::new(
            svc.clone(),
            SupervisorConfig {
                claude_binary: String::new(),
                cli_binary: None,
                worktree_base_dir: Default::default(),
                default_repo_root: None,
                proxy_url: None,
            },
        );
        svc.commit(|s| {
            let (run_id, _) = s.create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "task".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            s.create_task(
                &CreateTaskParams {
                    run_id,
                    title: "ready".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: serde_json::json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )?;
            Ok(())
        })
        .unwrap();
        let epoch = svc.capture_request_epoch(COMMAND).unwrap();
        svc.on_vault_locked(now_ms()).unwrap();
        assert!(scheduler.tick_claim_and_launch().await.unwrap().is_none());
        svc.on_vault_unlocked();
        assert!(
            svc.commit_admitted(COMMAND, epoch, |_| -> Result<(), _> {
                panic!("stale claim")
            })
            .is_err()
        );
        scope(svc.clone(), epoch, async {
            assert!(issue::<()>(|| panic!("lease")).is_err());
            assert!(spawn::<()>(|| panic!("spawn")).is_err());
            assert!(enqueue::<()>("session/prompt", || panic!("prompt")).is_err());
            enqueue("session/cancel", || Ok(())).unwrap();
            assert!(before_spawn() && unsubmitted());
        })
        .await;
        let current = svc.capture_request_epoch(COMMAND).unwrap();
        scope(svc.clone(), current, async {
            enqueue("initialize", || Ok(())).unwrap();
            assert!(unsubmitted());
            enqueue("turn/start", || Ok(())).unwrap();
            assert!(!unsubmitted());
        })
        .await;
        svc.commit(|s| {
            assert_eq!(
                s.conn
                    .query_row("SELECT count(*) FROM dispatches", [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
            assert!(s.claim_next(now_ms())?.is_some());
            Ok(())
        })
        .unwrap();
    }
}

#[cfg(test)]
#[path = "launch_resume_tests.rs"]
mod resume_tests;
