//! Separate authorization fences, observed process exit, and accounting.
//! Neither an authorization fence nor PID disappearance is a cost receipt.
use super::actor_io::ProcessExitProof;
use super::adapters::LivenessState;
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::params;
use serde_json::{Value, json};

impl OrchestrationStore {
    pub(super) fn budget_cycle_actor_recovery_required(
        &self,
        scope: &str,
    ) -> Result<bool, OrchestrationError> {
        let version: i32 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| store_err("read recovery schema version", e))?;
        if version < 15 {
            // Read-only attachment to an older writer: never infer proof.
            return Ok(true);
        }
        self.budget_scope_has_unresolved_actor(scope)
    }

    pub(super) fn has_fenced_exit_proof(&self, dispatch: &str) -> Result<bool, OrchestrationError> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM fenced_dispatch_exits WHERE dispatch_id=?1)",
                [dispatch],
                |r| r.get(0),
            )
            .map_err(|e| store_err("verify fenced exit receipt", e))
    }

    /// Resolve the state under the writer after stopping an owned actor.
    /// A receipt from a previous resident context cannot reclaim this epoch.
    pub(super) fn stopped_actor_state(
        &self,
        dispatch: &str,
        epoch: Option<i64>,
    ) -> Result<String, OrchestrationError> {
        let (state, current): (String, i64) = self
            .conn
            .query_row(
                "SELECT state,epoch FROM dispatches WHERE id=?1",
                [dispatch],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| store_err("check stopped actor epoch", e))?;
        if epoch.is_some_and(|value| value != current) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotLive",
            ));
        }
        Ok(state)
    }

    /// Use the same abandonment transaction for unexpected exit and shutdown.
    /// An absent handle or unverified process tree can fence but never prove exit.
    pub(super) fn fence_stopped_actor(
        &mut self,
        dispatch: &str,
        epoch: Option<i64>,
        proof: &ProcessExitProof,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.fence_stopped_actor(dispatch, epoch, proof, now));
        }
        match self.stopped_actor_state(dispatch, epoch)?.as_str() {
            "settled" => return Ok(()),
            "fenced" => (),
            _ => {
                self.abandon_dispatch(dispatch, now)?;
            }
        }
        if epoch.is_some() {
            self.record_fenced_exit(dispatch, proof, now)?;
        }
        Ok(())
    }

    /// Only the internal supervisor holding the actual owned actor can record
    /// its verified exit. This method is not reachable via a client command.
    pub(super) fn record_fenced_exit(
        &mut self,
        dispatch: &str,
        proof: &ProcessExitProof,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.record_fenced_exit(dispatch, proof, now));
        }
        if !proof.confirmed_exited || proof.liveness != LivenessState::ExitedReclaimed {
            return Ok(());
        }
        let inserted = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms,pid)
            SELECT id,?2,?3 FROM dispatches WHERE id=?1 AND state='fenced'",
                params![dispatch, now, proof.pid],
            )
            .map_err(|e| store_err("record verified fenced exit", e))?;
        if inserted == 1 {
            // Authorization remains fenced and the worktree quarantined.
            // A real process-tree exit proof alone permits reclaiming its slot.
            self.conn
                .execute(
                    "UPDATE dispatches SET slot_held=0 WHERE id=?1 AND state='fenced'",
                    [dispatch],
                )
                .map_err(|e| store_err("reclaim verified exited actor slot", e))?;
            self.append_event(
                None,
                dispatch,
                1,
                "dispatch.fenced_exit_confirmed",
                &json!({"dispatchId":dispatch,"confirmedAtMs":now}),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
            // Keep the fence, quarantine and uncertainty. Only canonical
            // usage evidence may reconcile an existing unknown charge.
            self.conn
                .execute_batch("SAVEPOINT fenced_cost_reconcile")
                .map_err(|e| store_err("begin fenced cost review", e))?;
            let result = self.reconcile_dispatch_budgets_from_ledger(dispatch, now);
            self.conn
                .execute_batch(if result.is_ok() {
                    "RELEASE fenced_cost_reconcile"
                } else {
                    "ROLLBACK TO fenced_cost_reconcile; RELEASE fenced_cost_reconcile"
                })
                .map_err(|e| store_err("finish fenced cost review", e))?;
            if let Err(err) = result {
                self.append_event(
                    None,
                    dispatch,
                    1,
                    "budget.fenced_reconciliation_pending",
                    &json!({"dispatchId":dispatch,"messageKey":err.message_key}),
                    now,
                )
                .map_err(|e| store_msg_err(&e))?;
            }
        }
        Ok(())
    }

    /// Scope-specific quiescence. A historic fence unrelated to this policy
    /// is not a reason to block renewal. Scope selection uses real task Run,
    /// adapter, environment, automation and review lineage; corrupt/missing
    /// attribution conservatively blocks rather than assuming no charge.
    pub(super) fn budget_scope_has_unresolved_actor(
        &self,
        scope: &str,
    ) -> Result<bool, OrchestrationError> {
        type Actor = (
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
        );
        let rows: Vec<Actor> = self.conn.prepare(
            "SELECT d.id,t.id,t.run_id,d.agent_id,d.environment_id,t.spec_json,d.state,d.submission,t.parent_task_id
             FROM dispatches d JOIN tasks t ON t.id=d.task_id
             WHERE d.state IN ('starting','active','stopping','fenced') OR (d.submission='sent_unobserved' AND d.settled_at IS NULL)"
        ).and_then(|mut stmt|stmt.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?)))?.collect::<rusqlite::Result<_>>())
          .map_err(|e|store_err("check scoped billable actors",e))?;
        for (dispatch, task, run, agent, environment, raw, state, submission, parent) in rows {
            let historical_hold: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM budget_reservations WHERE scope_key=?1 AND dispatch_id=?2)",params![scope,dispatch],|r|r.get(0)
            ).map_err(|e|store_err("check existing actor accounting",e))?;
            let mut spec: Value = match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(_) => return Ok(true),
            };
            if let Some(parent) = parent {
                spec = match super::delegate_mcp::inherit_budget(self, &run, &parent, &spec) {
                    Ok(bound) => bound,
                    Err(_) => return Ok(true),
                };
            }
            let explicit = spec["budgetScopeKey"].as_str();
            let mut scopes =
                self.matching_budget_scopes(Some(&run), &agent, &environment, explicit)?;
            if let Some(origin) = explicit.and_then(|s| s.strip_prefix("run:")) {
                scopes.extend(self.matching_budget_scopes(
                    Some(origin),
                    &agent,
                    &environment,
                    explicit,
                )?);
            }
            if let Some(trigger) = spec["triggerId"].as_str() {
                scopes.extend(self.matching_budget_scopes(
                    Some(&run),
                    &agent,
                    &environment,
                    Some(&format!("trigger:{trigger}")),
                )?);
            }
            // Persisted occurrence/revision lineage is additive, including
            // funding installed after the actor started without a hold.
            let (_, origins) =
                match super::revision_budget::bind_for_dispatch(self, &task, &run, &spec) {
                    Ok(v) => v,
                    Err(_) => return Ok(true),
                };
            for binding_run in
                std::iter::once(run.as_str()).chain(origins.iter().map(|o| o.run.as_str()))
            {
                if let Some(binding) = super::automation_budget::load_binding(self, binding_run)? {
                    scopes.extend(self.matching_budget_scopes(
                        binding.scope.strip_prefix("run:"),
                        &agent,
                        &environment,
                        Some(&binding.scope),
                    )?);
                    scopes.extend(self.matching_budget_scopes(
                        Some(binding_run),
                        &agent,
                        &environment,
                        Some(&format!("trigger:{}", binding.trigger)),
                    )?);
                }
            }
            for origin in origins {
                scopes.extend(self.matching_budget_scopes(
                    Some(&origin.run),
                    &agent,
                    &environment,
                    Some(&origin.explicit),
                )?);
                if let Some(origin_run) = origin.explicit.strip_prefix("run:") {
                    scopes.extend(self.matching_budget_scopes(
                        Some(origin_run),
                        &agent,
                        &environment,
                        Some(&origin.explicit),
                    )?);
                }
                if let Some(trigger) = origin.trigger {
                    scopes.extend(self.matching_budget_scopes(
                        Some(&origin.run),
                        &agent,
                        &environment,
                        Some(&format!("trigger:{trigger}")),
                    )?);
                }
            }
            if !historical_hold && !scopes.iter().any(|key| key == scope) {
                continue;
            }
            if state != "fenced" || !self.has_fenced_exit_proof(&dispatch)? {
                return Ok(true);
            }
            // The process has actually exited. A previously unmetered actor
            // may nevertheless have incurred a charge; do not assume a zero
            // amount for a later-installed matching policy.
            if !historical_hold {
                let observed_usage: bool = self
                    .conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM usage_records WHERE dispatch_id=?1)",
                        [&dispatch],
                        |r| r.get(0),
                    )
                    .map_err(|e| store_err("check unmetered fenced usage", e))?;
                if submission != "prepared" || observed_usage {
                    return Ok(true);
                }
            }
            // Associated reservation state is independently checked by the
            // period ledger. Unknown/reserved amounts still block renewal.
        }
        Ok(false)
    }
}
