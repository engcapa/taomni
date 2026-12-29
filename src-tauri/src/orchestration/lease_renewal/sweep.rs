//! Do slow provider revalidation outside the worker map and the SQLite
//! writer. Reconcile against the same live actor before the short commit.
use super::*;
use crate::orchestration::{
    supervisor::ActiveWorker, supervisor_actors::WorkerActor, worktree_mgr::ProvisionedWorktree,
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

struct Candidate {
    owner: Owner,
    actor: WorkerActor,
    worktree: Option<ProvisionedWorktree>,
    path: PathBuf,
}

impl WorkerActor {
    fn transport_live(&self) -> bool {
        match self {
            Self::Claude(actor) => actor.transport_live(),
            Self::Codex(actor) => actor.transport_live(),
            Self::Acp(actor) => actor.transport_live(),
            #[cfg(target_os = "linux")]
            Self::Pty(actor) => actor.transport_live(),
        }
    }
}

impl Candidate {
    fn capture(worker: &ActiveWorker, now: i64) -> Option<Self> {
        let file = worker.lease_file.as_ref()?;
        let owner = file.owner.as_ref()?;
        if worker.pending_resume.is_some() || owner.claim != worker.claim || !owner.due(now) {
            return None;
        }
        Some(Self {
            owner: owner.clone(),
            actor: worker.actor.clone(),
            worktree: worker.worktree.clone(),
            path: file.to_path_buf(),
        })
    }

    fn check(&self, runtime: &OrchestrationSupervisor) -> Result<bool> {
        let host = &runtime.service;
        let owner = &self.owner;
        if !owner.active(&*host.store_guard()?)? {
            return Ok(false);
        }
        if host.is_vault_locked()
            || host.vault_epoch() != owner.vault
            || owner.time(now_ms()) >= owner.expires
        {
            return Err(unavailable());
        }
        if !self.actor.transport_live() {
            return Ok(false);
        }
        billing_admission::with_renewal_pin(owner.billing.clone(), || {
            runtime.check_renewal_context(
                &self.actor,
                self.worktree.as_ref(),
                &self.path,
                &owner.claim,
                &owner.agent,
            )
        })?;
        Ok(true)
    }

    fn finish(
        self,
        runtime: &OrchestrationSupervisor,
        worker: &mut ActiveWorker,
        validated: Result<bool>,
    ) -> Result<()> {
        let owner = self.owner;
        let claim = &owner.claim;
        if worker.pending_resume.is_some()
            || worker.claim != *claim
            || !worker.actor.same_actor(&self.actor)
        {
            return Ok(());
        }
        let Some(file) = worker.lease_file.as_mut() else {
            return Ok(());
        };
        if file.to_path_buf() != self.path
            || file
                .owner
                .as_ref()
                .is_none_or(|now| now.claim != *claim || now.expires != owner.expires)
        {
            return Ok(());
        }
        let host = &runtime.service;
        let result = validated.and_then(|active| {
            if !active {
                return Ok(None);
            }
            owner.extend(host, file, now_ms(), || self.actor.transport_live())
        });
        match result {
            Ok(Some(deadline)) => {
                file.owner
                    .as_mut()
                    .ok_or_else(unavailable)?
                    .update_deadline(deadline);
            }
            Ok(None) => {}
            Err(_) => owner.fence(host)?,
        }
        Ok(())
    }
}

impl Owner {
    pub(super) fn fence(&self, host: &OrchestrationService) -> Result<()> {
        let claim = &self.claim;
        let retired = host.commit(|store| {
            if !self.active(store)? {
                return Ok(false);
            }
            let now = now_ms();
            store.abandon_dispatch(&claim.dispatch_id, now)?;
            store
                .append_event(
                    Some(&claim.run_id),
                    &claim.dispatch_id,
                    claim.epoch,
                    "dispatch.lease_lost",
                    &serde_json::json!({"epoch":claim.epoch}),
                    now,
                )
                .map_err(|_| unavailable())?;
            Ok(true)
        })?;
        if retired {
            host.leases.revoke_for_dispatch_epoch(
                &claim.dispatch_id,
                &claim.run_id,
                u64::try_from(claim.epoch).map_err(|_| unavailable())?,
            );
        }
        Ok(())
    }
}

impl OrchestrationSupervisor {
    pub(in crate::orchestration) async fn monitor_leases(
        self: Arc<Self>,
        cancel: CancellationToken,
    ) {
        if !self.managed {
            return;
        }
        let mut timer = tokio::time::interval(Duration::from_secs(10));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _=cancel.cancelled()=>return,
                _=timer.tick()=>{}
            }
            if self.service.is_frozen() {
                return;
            }
            if self.renew_workers(&cancel).await.is_err() {
                // Failed authorization audit or writer failure: never let a
                // possibly unowned live process continue under our lease.
                self.service.shutdown();
                return;
            }
        }
    }

    pub(in crate::orchestration) async fn renew_workers(
        self: &Arc<Self>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if !self.managed {
            return Ok(());
        }
        let due = {
            let workers = self.workers.lock().await;
            let now = now_ms();
            workers
                .values()
                .filter_map(|w| Candidate::capture(w, now))
                .collect::<Vec<_>>()
        };
        for candidate in due {
            if cancel.is_cancelled() || self.service.is_frozen() {
                break;
            }
            let runtime = self.clone();
            let (candidate, valid) = tokio::task::spawn_blocking(move || {
                let result = candidate.check(&runtime);
                (candidate, result)
            })
            .await
            .map_err(|_| unavailable())?;
            let mut workers = self.workers.lock().await;
            if cancel.is_cancelled() || self.service.is_frozen() {
                break;
            }
            if let Some(worker) = workers.get_mut(&candidate.owner.claim.dispatch_id) {
                candidate.finish(self, worker, valid)?;
            }
        }
        Ok(())
    }
}
