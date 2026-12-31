//! Dispatch abandonment, quarantine fencing, and verified retry transitions (§4.5 / O5).

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::json;

impl OrchestrationStore {
    pub fn abandon_dispatch(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        // Service commits already hold the transaction. Direct store recovery
        // callers must receive the same all-or-nothing fencing guarantee.
        if self.conn.is_autocommit() {
            return self.atomic(|store| store.abandon_dispatch(dispatch_id, now));
        }
        // A nested caller may catch or report the fencing error while keeping
        // its own transaction. Never leave a partially revoked lineage.
        self.conn
            .execute_batch("SAVEPOINT abandon_dispatch")
            .map_err(|e| store_err("begin dispatch fence", e))?;
        let result = self.abandon_dispatch_inner(dispatch_id, now);
        self.conn
            .execute_batch(if result.is_ok() {
                "RELEASE abandon_dispatch"
            } else {
                "ROLLBACK TO abandon_dispatch; RELEASE abandon_dispatch"
            })
            .map_err(|e| store_err("finish dispatch fence", e))?;
        result
    }

    fn abandon_dispatch_inner(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        #[cfg(target_os = "linux")]
        let observation = self.acp_before_fence(dispatch_id, now);
        let changed = self
            .conn
            .execute(
                "UPDATE dispatches SET state = 'fenced', fenced_at = ?2 WHERE id = ?1 AND state IN ('starting','active','stopping')",
                params![dispatch_id, now],
            )
            .map_err(|e| store_err("abandon dispatch failed", e))?;
        if changed == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotLive",
            ));
        }
        #[cfg(target_os = "linux")]
        super::managed_pty::exit_record::forget(self, dispatch_id)?;
        // Revoke before processing descendants. Unlike a proved successful
        // settlement, an abandoned attempt cannot authorize asynchronous work.
        super::grant_lineage::revoke_dispatch_lineage(self, dispatch_id, now)?;
        self.conn.execute(
            "UPDATE sessions SET liveness='unverifiable',foreground_state='disconnected',updated_at=?2 WHERE dispatch_id=?1",
            params![dispatch_id,now],
        ).map_err(|e|store_err("fence session liveness",e))?;
        self.conn
            .execute(
                "UPDATE worktrees SET quarantined = 1 WHERE owner_dispatch_id = ?1",
                params![dispatch_id],
            )
            .map_err(|e| store_err("quarantine worktree failed", e))?;
        self.conn
            .execute(
                "UPDATE questions SET status = 'cancelled', updated_at = ?2 WHERE dispatch_id = ?1 AND status = 'open'",
                params![dispatch_id, now],
            )
            .map_err(|e| store_err("close questions on abandon", e))?;
        self.conn.execute(
            "UPDATE question_wakes SET status='delivery_unknown' WHERE dispatch_id=?1 AND status='delivering'",
            [dispatch_id],
        ).map_err(|e| store_err("fence unconfirmed wake", e))?;
        self.conn
            .execute(
                "DELETE FROM resume_queue WHERE dispatch_id = ?1",
                params![dispatch_id],
            )
            .map_err(|e| store_err("clear resume queue on abandon", e))?;
        self.conn
            .execute(
                "UPDATE approvals SET state='expired',version=version+1 WHERE dispatch_id=?1
             AND state IN ('open','allowed') AND consumed_at IS NULL",
                [dispatch_id],
            )
            .map_err(|e| store_err("revoke fenced approvals", e))?;
        self.conn
            .execute(
                "UPDATE tasks SET state='failed',failure_reason='EXIT_UNVERIFIED',revision=revision+1,
             updated_at=?2 WHERE active_dispatch_id=?1",
                params![dispatch_id, now],
            )
            .map_err(|e| store_err("record unverified exit", e))?;
        let task_id: Option<String> = self
            .conn
            .query_row(
                "SELECT task_id FROM dispatches WHERE id = ?1",
                [dispatch_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup abandoned dispatch task", e))?;
        // R5-05: Immediately fence the abandoned consumer's mailbox generation and release unacked leases.
        self.rotate_mailbox_consumer(dispatch_id)?;
        if let Some(ref tid) = task_id {
            self.rotate_mailbox_consumer(tid)?;
        }
        // Retain budget reservation as `unknown` until manual reconciliation (CR-11).
        self.settle_dispatch_budgets(dispatch_id, "unknown", now)?;
        let seq = self
            .append_event(
                None,
                dispatch_id,
                1,
                "dispatch.fenced",
                &json!({ "dispatchId": dispatch_id, "fencedAt": now }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        #[cfg(target_os = "linux")]
        if let Some(before) = observation {
            self.keep_acp_observation(dispatch_id, now, seq, before);
        }
        Ok(seq)
    }

    /// Detect expiry or a narrowed/revoked ancestor even when a provider is
    /// busy and never calls Core again. Fencing is durable before the
    /// supervisor touches the process; hibernated attempts cannot resume.
    pub(super) fn reconcile_invalid_dispatch_authority(
        &mut self,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.reconcile_invalid_dispatch_authority(now));
        }
        let live = self
            .conn
            .prepare(
                "SELECT d.id,t.run_id FROM dispatches d JOIN tasks t ON t.id=d.task_id
             WHERE d.state IN ('starting','active')",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("read live dispatch authority", e))?;
        for (dispatch, run) in live {
            // An earlier ancestor's fencing may already have stopped this
            // descendant in the same writer transaction.
            let still_running: bool = self
                .conn
                .query_row(
                    "SELECT state IN ('starting','active') FROM dispatches WHERE id=?1",
                    [&dispatch],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("read dispatch authority state", e))?;
            if still_running
                && !super::grant_lineage::still_live(super::grant_lineage::dispatch_binding(
                    self, &run, &dispatch, now,
                ))?
            {
                self.abandon_dispatch(&dispatch, now)?;
            }
        }
        Ok(())
    }

    /// A cleanly detached provider has no resident actor to acknowledge a
    /// later stop. Use only the persisted proof for this exact attempt epoch,
    /// with its foreground slot released. Active hibernations remain
    /// resumable; a prior epoch's proof cannot settle a newer turn.
    pub(super) fn reconcile_detached_stopping_dispatches(
        &mut self,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.reconcile_detached_stopping_dispatches(now));
        }
        let detached = self.conn.prepare(
            "SELECT d.id,t.run_id FROM dispatches d JOIN tasks t ON t.id=d.task_id
             WHERE d.state='stopping' AND d.slot_held=0 AND t.active_dispatch_id=d.id
             AND EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=d.id AND s.context_generation=d.epoch
                AND s.foreground_state='hibernated' AND s.liveness='exited_recoverable')
             AND NOT EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=d.id AND s.context_generation=d.epoch
                AND (s.foreground_state!='hibernated' OR s.liveness!='exited_recoverable'))"
        ).and_then(|mut stmt|stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|e|store_err("read detached stop proofs",e))?;
        for (dispatch, run) in detached {
            match self.confirm_stop(&dispatch, now) {
                Ok(_) => {
                    self.conn.execute("UPDATE sessions SET liveness='exited_reclaimed',foreground_state='disconnected',updated_at=?2 WHERE dispatch_id=?1",params![dispatch,now])
                        .map_err(|e|store_err("settle detached exit",e))?;
                    self.settle_terminal_run(&run, now)?;
                }
                Err(err) if err.code == ErrorCode::EffectUnknown => {
                    // The tree is gone; an external result still needs
                    // reconciliation. Never invent an outcome.
                    self.abandon_dispatch(&dispatch, now)?;
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    pub fn retry_task(&mut self, task_id: &str, now: i64) -> Result<u64, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|store| store.retry_task(task_id, now));
        }
        let run: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT r.id,r.state FROM tasks t JOIN runs r ON r.id=t.run_id WHERE t.id=?1",
                [task_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("retry run authorization", e))?;
        let (run_id, run_state) = run.ok_or_else(|| {
            OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.taskNotFound")
        })?;
        if !matches!(run_state.as_str(), "active" | "settled" | "frozen") {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.runNotActive",
            ));
        }
        let state: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                params![task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("retry lookup failed", e))?;
        if !matches!(
            state.as_deref(),
            Some("failed" | "circuit_broken" | "cancelled")
        ) {
            return Err(OrchestrationError::new(
                ErrorCode::TaskNotReady,
                false,
                "orch.error.taskNotRetryable",
            ));
        }
        // Plan cancellation is a denial, not a failed approved execution.
        // Check both pending and durable historical cancellation provenance.
        self.verify_task_execution_approval(task_id)?;
        let unsafe_retry: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM effects WHERE task_id=?1 AND state IN ('unknown','dispatched','prepared','confirmed'))
             OR EXISTS(SELECT 1 FROM dispatches WHERE task_id=?1 AND (state IN ('starting','active','stopping','fenced') OR submission='sent_unobserved' AND settled_at IS NULL))
             OR EXISTS(SELECT 1 FROM worktrees WHERE task_id=?1 AND quarantined=1)
             OR EXISTS(SELECT 1 FROM p3_ssh_executions WHERE task_id=?1 AND liveness != 'exited_reclaimed')
             OR EXISTS(SELECT 1 FROM tasks WHERE id=?1 AND failure_reason='EFFECT_UNKNOWN')
             OR EXISTS(SELECT 1 FROM task_deps td JOIN tasks t ON t.id=td.depends_on_task_id WHERE td.task_id=?1 AND t.state!='completed')",
                [task_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("retry eligibility", e))?;
        if unsafe_retry {
            return Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.retryBlocked",
            ));
        }
        // Preserve the stronger, actionable recovery reason if both the
        // generation and an earlier external effect are unresolved. A frozen
        // Run still cannot be reopened or mutated by retry when the effect
        // checks pass.
        if run_state == "frozen" {
            return Err(OrchestrationError::new(
                ErrorCode::ProfileChanged,
                false,
                "orch.error.restoreReauthorizationRequired",
            ));
        }
        if !super::grant_lineage::pending_delegation_valid(self, &run_id, task_id, now)? {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.grantRevokedOrExpired",
            ));
        }
        // A settled Run may be explicitly reopened by its human controller's
        // retry command. Old attempts and grants are never revived, and the
        // normal claim path creates a new attempt subject to current gates.
        if run_state == "settled" {
            self.reopen_settled_run_for_retry(&run_id, now)?;
        }
        let ready_seq = self.next_ready_seq()?;
        self.conn
            .execute(
                "UPDATE tasks SET state = 'ready', active_dispatch_id = NULL, failure_reason=NULL,
                 ready_seq = ?2, revision = revision + 1, updated_at = ?3 WHERE id = ?1",
                params![task_id, ready_seq, now],
            )
            .map_err(|e| store_err("retry task update failed", e))?;
        self.append_event(
            None,
            task_id,
            1,
            "task.retried",
            &json!({ "taskId": task_id, "state": "ready" }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    pub fn cancel_task(&mut self, task_id: &str, now: i64) -> Result<u64, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|store| store.cancel_task(task_id, now));
        }
        let children = self.conn.prepare("SELECT id FROM tasks WHERE parent_task_id=?1 AND state NOT IN ('completed','cancelled')")
            .and_then(|mut s| s.query_map([task_id], |r| r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>())
            .map_err(|e| store_err("cancel children",e))?;
        for child in children {
            self.cancel_task(&child, now)?;
        }
        self.cancel_single_task(task_id, now)
    }

    /// Cancel precisely one authorization-dependent task. Grant lineage (as
    /// opposed to task parentage) may traverse normally completed tasks.
    pub(super) fn cancel_single_task(
        &mut self,
        task_id: &str,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        let row: Option<(String, Option<String>, String)> = self
            .conn
            .query_row(
                "SELECT run_id, active_dispatch_id, state FROM tasks WHERE id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("cancel lookup failed", e))?;
        let Some((run_id, active_disp, state)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.taskNotFound",
            ));
        };
        if matches!(state.as_str(), "completed" | "cancelled") {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.taskAlreadyTerminal",
            ));
        }
        self.conn.execute("UPDATE approvals SET state='expired', version=version+1 WHERE task_id=?1 AND consumed_at IS NULL AND state IN ('open','allowed')",[task_id])
            .map_err(|e| store_err("cancel approvals",e))?;
        // Cancel open questions & pending wakes so no wake fires after cancel.
        if let Some(disp_id) = active_disp.as_deref() {
            self.conn
                .execute(
                    "UPDATE questions SET status = 'cancelled', updated_at = ?2 WHERE dispatch_id = ?1 AND status = 'open'",
                    params![disp_id, now],
                )
                .map_err(|e| store_err("cancel open questions failed", e))?;
            self.conn
                .execute(
                    "DELETE FROM resume_queue WHERE dispatch_id = ?1",
                    params![disp_id],
                )
                .map_err(|e| store_err("delete resume queue on cancel", e))?;
            self.conn
                .execute(
                    "UPDATE dispatches SET state = 'stopping', outcome = 'cancelled' WHERE id = ?1 AND state IN ('starting','active')",
                    params![disp_id],
                )
                .map_err(|e| store_err("stop dispatch on cancel", e))?;
        } else {
            self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
            self.conn
                .execute(
                    "UPDATE tasks SET state = 'cancelled', revision = revision + 1, updated_at = ?2,
                     failure_reason = CASE WHEN COALESCE(json_extract(spec_json,'$.planOnly'),0)=1
                        AND (agent_id!='Taomni Built-in' OR attempt_count=0)
                        THEN 'PLAN_CANCELLED_UNAPPROVED' ELSE failure_reason END
                     WHERE id = ?1",
                    params![task_id, now],
                )
                .map_err(|e| store_err("cancel unstarted task failed", e))?;
        }
        self.conn
            .execute(
                "UPDATE grants SET revoked_at = ?2 WHERE dispatch_id IN
                 (SELECT id FROM dispatches WHERE task_id = ?1) AND revoked_at IS NULL",
                params![task_id, now],
            )
            .map_err(|e| store_err("revoke grants on cancel", e))?;
        self.append_event(
            Some(&run_id),
            task_id,
            1,
            "task.cancel_requested",
            &json!({ "taskId": task_id, "activeDispatchId": active_disp }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }
}
