//! Termination callbacks are bound to the actual physical actor and epoch.
use super::{
    LivenessState, OrchestrationError, OrchestrationSupervisor, ProcessExitProof, WorkerActor,
    now_ms,
};
use rusqlite::params;
use serde_json::json;

impl OrchestrationSupervisor {
    /// Remove a resident actor handle after clean hibernation exit while preserving worktree & session
    /// so a future wake can resume via Path B (`--resume` / `thread/resume`, R4-08).
    pub(crate) async fn detach_hibernated_worker(
        &self,
        dispatch_id: &str,
        exit_code: Option<i32>,
        actor: &WorkerActor,
        event_epoch: i64,
    ) {
        let mut workers = self.workers.lock().await;
        let Some(current) = workers
            .get(dispatch_id)
            .filter(|w| w.actor.same_actor(actor))
        else {
            return;
        };
        if current.pending_resume.is_some() || current.claim.epoch != event_epoch {
            drop(workers);
            let _ = self
                .handle_abnormal_disconnect(
                    dispatch_id,
                    "exit_during_resident_handoff",
                    Some(actor),
                )
                .await;
            return;
        }
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = workers.remove(dispatch_id);
        let proof = if let Some(w) = worker {
            if let Some(ref f) = w.lease_file {
                let _ = f.retire();
            }
            let proof = w.actor.stop().await;
            if proof.confirmed_exited
                && let Some(ref wt) = w.worktree
                && wt.worktree_path.exists()
            {
                let _ = self.worktrees.preserve_attempt_artifacts(
                    &self.service,
                    wt,
                    &w.claim.task_id,
                    dispatch_id,
                    now_ms(),
                );
            }
            Some((proof, w.claim.epoch))
        } else {
            None
        };
        // EOF and an optional provider exit-code event are not OS proof. A
        // hibernated session may be resumed only after the owned tree stopped
        // cleanly. Unknown or nonzero exit must fence the old attempt.
        let Some((proof, epoch)) = proof else {
            // No owned handle means no receipt. Preserve the existing fence.
            let _ = self
                .service
                .commit(|s| s.abandon_dispatch(dispatch_id, now_ms()).map(|_| ()));
            return;
        };
        if !proof.confirmed_exited
            || proof.exit_code != Some(0)
            || exit_code.is_some_and(|code| code != 0)
        {
            if self
                .service
                .commit(|s| s.fence_stopped_actor(dispatch_id, Some(epoch), &proof, now_ms()))
                .is_err()
            {
                self.service.shutdown();
                return;
            }
            if proof.confirmed_exited {
                self.remove_terminal_provider_home(dispatch_id);
            }
            return;
        }
        let recorded = self.service.commit(|s| {
            if s.stopped_actor_state(dispatch_id, Some(epoch))? == "fenced" {
                return s.record_fenced_exit(dispatch_id, &proof, now_ms());
            }
            let changed = s.conn.execute(
                "UPDATE sessions SET liveness='exited_recoverable',foreground_state='hibernated',updated_at=?3
                 WHERE dispatch_id=?1 AND context_generation=?2
                   AND EXISTS(SELECT 1 FROM dispatches d WHERE d.id=?1 AND d.epoch=?2 AND d.slot_held=0
                       AND d.state IN ('active','stopping'))",
                params![dispatch_id, epoch, now_ms()],
            ).map_err(|e|super::super::scheduler::store_err("persist detached exit proof",e))?;
            if changed == 0 { return Ok(()) }
            // R5-05: Invalidate hibernated process's mailbox consumer generation on detach.
            s.rotate_mailbox_consumer(dispatch_id)?;
            if let Ok(tid) = s.conn.query_row(
                "SELECT task_id FROM dispatches WHERE id = ?1",
                [dispatch_id],
                |r| r.get::<_, String>(0),
            ) {
                s.rotate_mailbox_consumer(&tid)?;
            }
            Ok(())
        });
        if recorded.is_err() {
            self.service.shutdown();
        }
    }

    /// R4-08: Handle classified actor terminal outcomes (`auth_required`, `failed`, `cancelled`,
    /// `exited_without_done`): preserve worktree artifacts (never losing edits!), revoke leases,
    /// stop resident actor cleanly, settle/freeze budgets, release foreground slot, and record
    /// recoverable failure/cancellation state on dispatch & task.
    pub(crate) async fn handle_actor_terminal_outcome(
        &self,
        dispatch_id: &str,
        outcome_kind: &str,
        stop_reason: &str,
        actor: &WorkerActor,
        event_epoch: i64,
    ) -> Result<Option<ProcessExitProof>, OrchestrationError> {
        let mut workers = self.workers.lock().await;
        let Some(current) = workers
            .get(dispatch_id)
            .filter(|w| w.actor.same_actor(actor))
        else {
            return Ok(None);
        };
        if current.pending_resume.is_some() || current.claim.epoch != event_epoch {
            if outcome_kind == "exited_without_done" {
                drop(workers);
                return self
                    .handle_abnormal_disconnect(
                        dispatch_id,
                        "exit_during_resident_handoff",
                        Some(actor),
                    )
                    .await
                    .map(Some);
            }
            return Ok(None);
        }
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = workers.remove(dispatch_id);
        let (proof, run_id, task_id, wt_opt, epoch) = if let Some(w) = worker {
            if let Some(ref f) = w.lease_file {
                let _ = f.retire();
            }
            let p = w.actor.stop().await;
            (
                p,
                Some(w.claim.run_id),
                Some(w.claim.task_id),
                w.worktree,
                Some(w.claim.epoch),
            )
        } else {
            (
                ProcessExitProof {
                    pid: None,
                    confirmed_exited: false,
                    exit_code: None,
                    liveness: LivenessState::Unverifiable,
                },
                None,
                None,
                None,
                None,
            )
        };

        let mut fully_preserved = true;
        if let (Some(wt), Some(tid)) = (wt_opt.as_ref(), task_id.as_deref()) {
            if wt.worktree_path.exists() {
                match self.worktrees.preserve_attempt_artifacts(
                    &self.service,
                    wt,
                    tid,
                    dispatch_id,
                    now_ms(),
                ) {
                    Ok(art) => fully_preserved = art.fully_preserved,
                    Err(_) => {
                        fully_preserved = false;
                        let _ = self.service.commit(|s| {
                            let _ = s.conn.execute(
                                "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                                [&wt.worktree_id],
                            );
                            Ok(())
                        });
                    }
                }
            }
        }

        if !proof.confirmed_exited {
            // The process may still own the worktree and outstanding external
            // effects. Use the canonical abandonment transaction (mailboxes,
            // approvals, wake queue, reservation and quarantine), not settled.
            self.service
                .commit(|s| s.fence_stopped_actor(dispatch_id, epoch, &proof, now_ms()))?;
            return Ok(Some(proof));
        }
        let (disp_outcome, task_state, failure_reason, event_name, budget_outcome) =
            match outcome_kind {
                "auth_required" => (
                    "failed",
                    "failed",
                    "AUTH_REQUIRED",
                    "dispatch.auth_required",
                    "settled",
                ),
                "cancelled" => (
                    "cancelled",
                    "cancelled",
                    "INTERRUPTED",
                    "dispatch.interrupted",
                    "settled",
                ),
                "exited_without_done" => (
                    "failed",
                    "failed",
                    "ACTOR_EXITED_WITHOUT_WORKER_DONE",
                    "dispatch.exited_without_done",
                    "unknown",
                ),
                _ => (
                    "failed",
                    "failed",
                    stop_reason,
                    "dispatch.failed",
                    "settled",
                ),
            };
        let settled = self.service.commit(|s| {
            // Another writer can fence the actor while we wait for the store.
            // Timestamp this confirmation under the same lock as the state check.
            let now = now_ms();
            match s.stopped_actor_state(dispatch_id, epoch)?.as_str() {
                "fenced" => {
                    s.record_fenced_exit(dispatch_id, &proof, now)?;
                    return Ok(false);
                }
                "settled" => return Ok(false),
                _ => (),
            }
            use super::super::scheduler::store_err;
            s.conn.execute(
                "UPDATE sessions SET liveness='exited_reclaimed', foreground_state=?2, updated_at=?3
                 WHERE dispatch_id=?1",
                params![dispatch_id, outcome_kind, now],
            ).map_err(|e| store_err("settle actor session", e))?;
            s.conn.execute(
                "UPDATE approvals SET state = 'expired', version = version + 1
                 WHERE dispatch_id = ?1 AND state IN ('open', 'allowed') AND consumed_at IS NULL",
                [dispatch_id],
            ).map_err(|e| store_err("expire actor approvals", e))?;
            s.conn.execute(
                "UPDATE dispatches SET state='settled', outcome=?2, slot_held=0, settled_at=?3
                 WHERE id=?1 AND state IN ('starting', 'active', 'stopping')",
                params![dispatch_id, disp_outcome, now],
            ).map_err(|e| store_err("settle terminal actor", e))?;
            if let Some(ref tid) = task_id {
                s.conn.execute(
                    "UPDATE tasks SET state = ?2, active_dispatch_id = NULL, failure_reason = ?3,
                     revision = revision + 1, updated_at = ?4
                     WHERE id = ?1 AND active_dispatch_id=?5 AND state IN ('running', 'waiting_input')",
                    params![tid, task_state, failure_reason, now, dispatch_id],
                ).map_err(|e| store_err("settle actor task", e))?;
            }
            // Every outcome handled here is non-successful; only normal
            // successful settlement may preserve asynchronous delegation.
            super::super::grant_lineage::revoke_dispatch_lineage(s, dispatch_id, now)?;
            s.settle_dispatch_budgets(dispatch_id, budget_outcome, now)?;
            s.append_event(
                run_id.as_deref(),
                dispatch_id,
                1,
                event_name,
                &json!({
                    "dispatchId": dispatch_id,
                    "taskId": task_id,
                    "outcome": disp_outcome,
                    "stopReason": stop_reason,
                    "failureReason": failure_reason,
                    "confirmedExited": proof.confirmed_exited,
                    "fullyPreserved": fully_preserved
                }),
                now,
            ).map_err(|e| super::super::scheduler::store_msg_err(&e))?;
            Ok(true)
        })?;

        self.remove_terminal_provider_home(dispatch_id);
        // Clean up worktree ONLY on explicit cancellation when artifacts are 100% preserved;
        // preserve on disk for failure/auth/unexpected-exit recovery!
        if settled && outcome_kind == "cancelled" && fully_preserved {
            if let Some(ref wt) = wt_opt {
                let _ = self
                    .worktrees
                    .safe_cleanup(&self.service, &wt.worktree_id, &proof);
            }
        }
        Ok(Some(proof))
    }
}
