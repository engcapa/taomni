//! Exit ownership and failed launch fencing. Exit receipts never settle costs.
use super::super::supervisor_lease::PublishedLease;
use super::super::{
    actor_io::ProcessExitProof,
    adapters::LivenessState,
    contract::{ErrorCode, OrchestrationError},
    scheduler::ClaimedDispatch,
    store::now_ms,
};
use super::super::{supervisor_actors::WorkerActor, worktree_mgr::ProvisionedWorktree};
use super::{ActiveWorker, OrchestrationSupervisor};
use serde_json::json;

pub(super) fn unavailable() -> ProcessExitProof {
    ProcessExitProof {
        pid: None,
        confirmed_exited: false,
        exit_code: None,
        liveness: LivenessState::Unverifiable,
    }
}

pub(super) fn verify_owner(
    s: &super::super::store::OrchestrationStore,
    worker: &ActiveWorker,
) -> Result<i64, OrchestrationError> {
    if let Some(next) = &worker.pending_resume {
        s.verify_stopped_handoff(&worker.claim, next)?;
        Ok(next.epoch)
    } else {
        s.verify_stopped_claim(&worker.claim)?;
        Ok(worker.claim.epoch)
    }
}

impl OrchestrationSupervisor {
    /// Fence the exact resumed attempt before waiting for its owned process.
    /// A retired proof is accepted only from the launch routine that removed
    /// the old actor before attempting to create any replacement.
    pub(in crate::orchestration) async fn fence_failed_resume(
        &self,
        claim: &ClaimedDispatch,
        retired: Option<&ProcessExitProof>,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        self.service.leases.revoke_for_dispatch_epoch(
            &claim.dispatch_id,
            &claim.run_id,
            claim.epoch as u64,
        );
        let mut workers = self.workers.lock().await;
        if let Some(w) = workers.get(&claim.dispatch_id) {
            if w.pending_resume.as_ref() == Some(claim)
                && super::super::budget_actor_recovery::is_resume_handoff(&w.claim, claim)
            {
                self.service.leases.revoke_for_dispatch_epoch(
                    &w.claim.dispatch_id,
                    &w.claim.run_id,
                    w.claim.epoch as u64,
                );
            }
        }
        let fenced = self.service.commit(|s| {
            s.verify_stopped_claim(claim)?;
            if let Some(w) = workers.get(&claim.dispatch_id) {
                if verify_owner(s, w)? != claim.epoch {
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.dispatchNotLive",
                    ));
                }
            }
            if super::super::launch_admission::unsubmitted() {
                s.release_unsubmitted_resume(claim, now_ms())?;
            }
            s.fence_stopped_actor(
                &claim.dispatch_id,
                Some(claim.epoch),
                &unavailable(),
                now_ms(),
            )
        });
        if let Err(error) = &fenced {
            // A persistence failure cannot release an owned process. Only
            // stop a worker whose in-memory claim or exact pending handoff
            // matches this attempt; a mismatched dispatch is never reclaimed.
            let owned = workers.get(&claim.dispatch_id).is_some_and(|w| {
                w.claim == *claim
                    || (w.pending_resume.as_ref() == Some(claim)
                        && super::super::budget_actor_recovery::is_resume_handoff(&w.claim, claim))
            });
            if error.message_key == "orch.error.dispatchNotLive"
                || (!owned && (workers.contains_key(&claim.dispatch_id) || retired.is_none()))
            {
                return Err(error.clone());
            }
            self.service.shutdown();
        }
        let proof = if let Some(w) = workers.remove(&claim.dispatch_id) {
            if let Some(file) = w.lease_file.as_ref() {
                let _ = file.retire();
            }
            w.actor.stop().await
        } else {
            retired.cloned().unwrap_or_else(unavailable)
        };
        let recorded = self.service.commit(|s| {
            s.verify_stopped_claim(claim)?;
            s.fence_stopped_actor(&claim.dispatch_id, Some(claim.epoch), &proof, now_ms())
        });
        drop(workers);
        if recorded.is_err() {
            self.service.shutdown();
        }
        recorded?;
        fenced?;
        if proof.confirmed_exited {
            self.remove_terminal_provider_home(&claim.dispatch_id);
        }
        Ok(proof)
    }

    /// Unexpected disconnect while a resident handoff is pending must use
    /// the actual pending claim, not treat a one-epoch difference as proof.
    pub(crate) async fn handle_abnormal_disconnect(
        &self,
        dispatch_id: &str,
        reason: &str,
        expected_actor: Option<&WorkerActor>,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        let mut workers = self.workers.lock().await;
        if expected_actor.is_some_and(|expected| {
            !workers
                .get(dispatch_id)
                .is_some_and(|w| w.actor.same_actor(expected))
        }) {
            return Ok(unavailable());
        }
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = workers.remove(dispatch_id);
        let proof = if let Some(w) = &worker {
            if let Some(f) = &w.lease_file {
                let _ = f.retire();
            }
            w.actor.stop().await
        } else {
            unavailable()
        };
        let recorded = self.service.commit(|s| {
            let epoch = worker.as_ref().map(|w| verify_owner(s,w)).transpose()?;
            let state = s.stopped_actor_state(dispatch_id,epoch)?;
            s.fence_stopped_actor(dispatch_id,epoch,&proof,now_ms())?;
            if matches!(state.as_str(), "fenced" | "settled") { return Ok(()); }
            s.append_event(worker.as_ref().map(|w|w.claim.run_id.as_str()),dispatch_id,1,
                "dispatch.disconnected_unverifiable",&json!({"dispatchId":dispatch_id,"reason":reason,"confirmedExited":proof.confirmed_exited}),now_ms()).map_err(|e|super::super::scheduler::store_msg_err(&e))?;
            Ok(())
        });
        drop(workers);
        if recorded.is_err() {
            self.service.shutdown();
        }
        recorded?;
        if proof.confirmed_exited {
            self.remove_terminal_provider_home(dispatch_id);
        }
        Ok(proof)
    }
    pub(in crate::orchestration) async fn cleanup_failed_start(
        &self,
        claim: &ClaimedDispatch,
        lease_file: Option<&PublishedLease>,
        provisioned: Option<&ProvisionedWorktree>,
        actor: Option<&WorkerActor>,
        err: &OrchestrationError,
    ) {
        self.cleanup_failed_start_with_proof(claim, lease_file, provisioned, actor, None, err)
            .await;
    }

    pub(in crate::orchestration) async fn cleanup_failed_start_with_proof(
        &self,
        claim: &ClaimedDispatch,
        lease_file: Option<&PublishedLease>,
        provisioned: Option<&ProvisionedWorktree>,
        actor: Option<&WorkerActor>,
        known_exit: Option<ProcessExitProof>,
        err: &OrchestrationError,
    ) {
        self.service.leases.revoke_for_dispatch_epoch(
            &claim.dispatch_id,
            &claim.run_id,
            claim.epoch as u64,
        );
        if let Some(lf) = lease_file {
            let _ = lf.retire();
        }
        let proof = match actor {
            Some(a) => a.stop().await,
            None => known_exit.unwrap_or_else(|| ProcessExitProof {
                pid: None,
                confirmed_exited: lease_file.is_none() || err.code == ErrorCode::ToolUnavailable,
                exit_code: None,
                liveness: if lease_file.is_none() || err.code == ErrorCode::ToolUnavailable {
                    LivenessState::ExitedReclaimed
                } else {
                    LivenessState::Unverifiable
                },
            }),
        };
        let verified = proof.confirmed_exited && proof.liveness == LivenessState::ExitedReclaimed;
        let recorded = self.service.commit(|s| {
            s.verify_stopped_claim(claim)?;
            let state = s.stopped_actor_state(&claim.dispatch_id, Some(claim.epoch))?;
            let unknown_submission: bool = s
                .conn
                .query_row(
                    "SELECT submission='sent_unobserved' FROM dispatches WHERE id=?1",
                    [&claim.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| {
                    super::super::scheduler::store_err("read failed launch submission", e)
                })?;
            if verified
                && state == "starting"
                && !unknown_submission
                && err.code != ErrorCode::EffectUnknown
            {
                s.record_start_failure(&claim.dispatch_id, &err.message_key, now_ms())?;
                Ok(true)
            } else {
                s.fence_stopped_actor(&claim.dispatch_id, Some(claim.epoch), &proof, now_ms())?;
                Ok(false)
            }
        });
        if recorded.is_err() {
            self.service.shutdown();
        }
        if verified {
            self.remove_terminal_provider_home(&claim.dispatch_id);
        }
        if let Some(wt) = provisioned {
            if matches!(recorded, Ok(true)) {
                let _ = self
                    .worktrees
                    .safe_cleanup(&self.service, &wt.worktree_id, &proof);
            } else {
                let _ = self.service.commit(|s| {
                    s.conn
                        .execute(
                            "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                            [&wt.worktree_id],
                        )
                        .map_err(|e| {
                            super::super::scheduler::store_err("quarantine failed start wt", e)
                        })?;
                    Ok(())
                });
            }
        }
    }
}
