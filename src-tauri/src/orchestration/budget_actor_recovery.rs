//! Separate authorization fences, observed process exit, and accounting.
//! Neither an authorization fence nor PID disappearance is a cost receipt.
use super::actor_io::ProcessExitProof;
use super::adapters::LivenessState;
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{ClaimedDispatch, store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::params;
use serde_json::{Value, json};

/// Join the recorded exit (f) to the fenced dispatch (d). The v15 import
/// requires a post-fence observation. Apply the same ordering to live
/// evidence before charging or allowing the next budget period.
pub(super) const FENCED_EXIT: &str = "f.dispatch_id=d.id AND d.state='fenced' AND d.slot_held=0
    AND typeof(d.created_at)='integer' AND typeof(d.fenced_at)='integer'
    AND typeof(f.confirmed_at_ms)='integer' AND d.created_at<=d.fenced_at
    AND d.fenced_at<=f.confirmed_at_ms";

pub(super) fn is_resume_handoff(old: &ClaimedDispatch, new: &ClaimedDispatch) -> bool {
    new.resumed
        && old.dispatch_id == new.dispatch_id
        && old.task_id == new.task_id
        && old.run_id == new.run_id
        && old.attempt_seq == new.attempt_seq
        && old.epoch.checked_add(1) == Some(new.epoch)
}

impl OrchestrationStore {
    pub(super) fn verify_stopped_claim(
        &self,
        claim: &ClaimedDispatch,
    ) -> Result<(), OrchestrationError> {
        let valid: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE d.id=?1 AND t.id=?2 AND t.run_id=?3 AND d.attempt_seq=?4 AND d.epoch=?5)",
            params![claim.dispatch_id,claim.task_id,claim.run_id,claim.attempt_seq,claim.epoch], |r|r.get(0)
        ).map_err(|e|store_err("verify stopped claim",e))?;
        if !valid {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotLive",
            ));
        }
        Ok(())
    }

    /// Called before fencing can convert reservations to unknown. Only the
    /// supervisor tick that still owns an unsent prompt may release this turn.
    pub(super) fn release_unsubmitted_resume(
        &mut self,
        claim: &ClaimedDispatch,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.verify_stopped_claim(claim)?;
        let turn = format!("resume-{}", claim.epoch);
        let unlinked:bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE entity_id=?1 AND event_type='dispatch.resumed'
                AND json_extract(projection_json,'$.taskId')=?2 AND json_extract(projection_json,'$.epoch')=?3)
             AND NOT EXISTS(SELECT 1 FROM reservation_turn_links
                WHERE dispatch_id=?1 AND reservation_turn_id=?4)
             AND NOT EXISTS(SELECT 1 FROM reservation_request_links
                WHERE dispatch_id=?1 AND reservation_turn_id=?4)",
            params![claim.dispatch_id,claim.task_id,claim.epoch,turn],|r|r.get(0)
        ).map_err(|e|store_err("verify unsubmitted resume",e))?;
        if claim.resumed && unlinked {
            self.release_unstarted_budget_turn(&claim.dispatch_id, &turn, now)?;
        }
        Ok(())
    }

    /// The old actor may prove exit for the new epoch only with its exact
    /// supervisor-owned pending handoff and the persisted resume event.
    pub(super) fn verify_stopped_handoff(
        &self,
        old: &ClaimedDispatch,
        new: &ClaimedDispatch,
    ) -> Result<(), OrchestrationError> {
        self.verify_stopped_claim(new)?;
        let valid = is_resume_handoff(old,new) && self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE entity_id=?1 AND event_type='dispatch.resumed'
             AND json_extract(projection_json,'$.taskId')=?2 AND json_extract(projection_json,'$.epoch')=?3)",
            params![new.dispatch_id,new.task_id,new.epoch],|r|r.get::<_,bool>(0)
        ).map_err(|e|store_err("verify resident handoff event",e))?;
        if !valid {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotLive",
            ));
        }
        Ok(())
    }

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
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM dispatches d
                   JOIN fenced_dispatch_exits f ON {FENCED_EXIT} WHERE d.id=?1)"
                ),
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
            SELECT id,?2,?3 FROM dispatches WHERE id=?1 AND state='fenced'
              AND typeof(created_at)='integer' AND typeof(fenced_at)='integer'
              AND created_at<=fenced_at AND fenced_at<=?2",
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
        self.actor_outside_budget_holds(scope, &std::collections::HashSet::new())
    }

    /// Only the current unresolved turn of an identified dispatch can be
    /// carried. Matching actors with no coverage must still block the close.
    pub(super) fn actor_outside_budget_holds(
        &self,
        scope: &str,
        held: &std::collections::HashSet<String>,
    ) -> Result<bool, OrchestrationError> {
        self.uncovered_actor(scope, held, None, None)
    }

    /// A fresh account ceiling does not own previously settled run turns.
    /// Only the independent comparison can supply the fully signed set.
    /// General renewal, carry and recovery never grant this exception.
    pub(super) fn unused_limit_has_uncovered_actor(
        &self,
        scope: &str,
        run: &str,
        issued_at: i64,
        funded: &std::collections::HashSet<&str>,
    ) -> Result<bool, OrchestrationError> {
        self.uncovered_actor(
            scope,
            &Default::default(),
            Some((run, issued_at, funded)),
            None,
        )
    }

    /// Only a personal limit in an approved restricted run can distinguish
    /// a different, fully accounted contributor of that same run. Generic
    /// renewal, explicit scopes and recovery still use the full actor set.
    pub(super) fn restricted_actor_unresolved(
        &self,
        scope: &str,
        run_scope: &str,
        member: &str,
    ) -> Result<bool, OrchestrationError> {
        self.uncovered_actor(scope, &Default::default(), None, Some((run_scope, member)))
    }

    fn uncovered_actor(
        &self,
        scope: &str,
        held: &std::collections::HashSet<String>,
        original: Option<(&str, i64, &std::collections::HashSet<&str>)>,
        restricted: Option<(&str, &str)>,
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
            let direct = parent.is_none()
                && environment == "local"
                && spec.get("triggerId").is_none()
                && spec.get("budgetScopeKey").is_none();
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
            let mut independent = direct && origins.is_empty();
            for binding_run in
                std::iter::once(run.as_str()).chain(origins.iter().map(|o| o.run.as_str()))
            {
                if let Some(binding) = super::automation_budget::load_binding(self, binding_run)? {
                    independent = false;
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
            if historical_hold && held.contains(&dispatch) {
                continue;
            }
            if state != "fenced" || !self.has_fenced_exit_proof(&dispatch)? {
                return Ok(true);
            }
            // The process has actually exited. A previously unmetered actor
            // may nevertheless have incurred a charge; do not assume a zero
            // amount for a later-installed matching policy.
            if !historical_hold {
                if let Some((approved, member)) = restricted
                    && independent
                    && submission == "accepted"
                    && approved.strip_prefix("run:") == Some(run.as_str())
                    && super::budget_cycles::restricted::other_payer(
                        self, scope, member, &run, &dispatch,
                    )?
                {
                    continue;
                }
                if let Some((origin, issued, funded)) = original
                    && run == origin
                    && funded.contains(dispatch.as_str())
                {
                    let closed: bool = self
                        .conn
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM fenced_dispatch_exits f
                         JOIN dispatches d ON d.id=f.dispatch_id
                         WHERE f.dispatch_id=?1 AND d.slot_held=0
                           AND f.confirmed_at_ms BETWEEN d.created_at AND ?2)",
                            params![dispatch, issued],
                            |r| r.get(0),
                        )
                        .map_err(|e| store_err("verify original fenced budget exit", e))?;
                    if !closed {
                        return Ok(true);
                    }
                    continue;
                }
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

#[cfg(test)]
mod r44_tests {
    use super::*;
    use crate::orchestration::contract::{
        AnswerQuestionParams, AskQuestionParams, CreateRunParams, CreateTaskParams,
    };
    #[test]
    fn r44_only_exact_persisted_resident_handoff_can_reclaim_new_epoch() {
        let mut s = OrchestrationStore::open_in_memory("r44-handoff").unwrap();
        let (run, _) = s
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "handoff".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                100,
            )
            .unwrap();
        s.create_task(
            &CreateTaskParams {
                run_id: run.clone(),
                title: "work".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            101,
        )
        .unwrap();
        let old = s.claim_next(102).unwrap().unwrap();
        s.mark_dispatch_active(&old.dispatch_id, 103).unwrap();
        let (q, _) = s
            .ask_question(
                &AskQuestionParams {
                    dispatch_id: old.dispatch_id.clone(),
                    question_id: None,
                    body: "Continue?".into(),
                    allowed_responders: vec!["human".into()],
                    deadline_ms: None,
                },
                104,
            )
            .unwrap();
        s.on_provider_idle(&old.dispatch_id, 105).unwrap();
        s.answer_question(
            "human",
            &AnswerQuestionParams {
                question_id: q,
                dispatch_id: old.dispatch_id.clone(),
                revision: "1".into(),
                body: "yes".into(),
            },
            106,
        )
        .unwrap();
        let new = s.claim_next(107).unwrap().unwrap();
        assert!(new.resumed);
        assert!(is_resume_handoff(&old, &new));
        assert!(
            s.stopped_actor_state(&old.dispatch_id, Some(old.epoch))
                .is_err()
        );
        let mut wrong = old.clone();
        wrong.attempt_seq += 1;
        assert!(s.verify_stopped_handoff(&wrong, &new).is_err());
        let mut wrong = new.clone();
        wrong.epoch += 1;
        assert!(s.verify_stopped_handoff(&old, &wrong).is_err());
        s.verify_stopped_handoff(&old, &new).unwrap();
        let turn = format!("resume-{}", new.epoch);
        s.set_budget_policy("test", 100, None, 105).unwrap();
        for id in ["previous", turn.as_str()] {
            s.reserve_budget_turn("test", &new.dispatch_id, id, Some(10), true, 107)
                .unwrap();
        }
        assert!(s.release_unsubmitted_resume(&wrong, 108).is_err());
        let state = |s: &OrchestrationStore, id: &str| {
            s.conn
                .query_row(
                    "SELECT state FROM budget_reservations WHERE scope_key='test' AND turn_id=?1",
                    [id],
                    |r| r.get::<_, String>(0),
                )
                .unwrap()
        };
        s.conn.execute_batch("SAVEPOINT linked_resume").unwrap();
        s.record_reservation_turn_link(&new.dispatch_id, &turn, Some("native-turn"), None, 108)
            .unwrap();
        s.release_unsubmitted_resume(&new, 108).unwrap();
        assert_eq!(state(&s, &turn), "reserved");
        s.conn
            .execute_batch("ROLLBACK TO linked_resume; RELEASE linked_resume")
            .unwrap();
        s.release_unsubmitted_resume(&new, 108).unwrap();
        assert_eq!(state(&s, &turn), "released");
        assert_eq!(state(&s, "previous"), "reserved");
        // This is a store-proof contract test, not OS process evidence.
        let unknown = ProcessExitProof {
            pid: None,
            exit_code: None,
            confirmed_exited: false,
            liveness: LivenessState::Unverifiable,
        };
        s.fence_stopped_actor(&new.dispatch_id, Some(new.epoch), &unknown, 108)
            .unwrap();
        assert!(!s.has_fenced_exit_proof(&new.dispatch_id).unwrap());
        assert_eq!(state(&s, &turn), "released");
        assert_eq!(state(&s, "previous"), "unknown");
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT slot_held FROM dispatches WHERE id=?1",
                    [&new.dispatch_id],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        let proof = ProcessExitProof {
            pid: Some(42),
            exit_code: Some(1),
            confirmed_exited: true,
            liveness: LivenessState::ExitedReclaimed,
        };
        s.verify_stopped_handoff(&old, &new).unwrap();
        s.fence_stopped_actor(&new.dispatch_id, Some(new.epoch), &proof, 109)
            .unwrap();
        assert!(s.has_fenced_exit_proof(&new.dispatch_id).unwrap());
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT slot_held FROM dispatches WHERE id=?1",
                    [&new.dispatch_id],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
    }
}
