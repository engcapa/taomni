//! Dispatch slot claiming, settlement (O2), cancellation, fencing, and retry lifecycle (§4.2–§4.5).

use super::contract::{
    ErrorCode, OrchestrationError, SubmissionState, WorkerDoneParams, WorkerOutcome,
};
use super::scheduler::{CIRCUIT_BREAKER_STREAK, ClaimedDispatch, store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use uuid::Uuid;

impl OrchestrationStore {
    pub fn active_slot_count(&self) -> Result<usize, OrchestrationError> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM dispatches WHERE slot_held = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|e| store_err("count active slots failed", e))?;
        Ok(count as usize)
    }

    /// Claim next eligible resume or ready task respecting `max_concurrent_slots` and Run fairness.
    pub fn claim_next(&mut self, now: i64) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        self.claim_in_run(now, None)
    }

    pub(crate) fn claim_in_run(
        &mut self,
        now: i64,
        run: Option<&str>,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        if self.active_slot_count()? >= self.max_concurrent_slots {
            return Ok(None);
        }

        // Collect eligible resume & ready candidates so a budget-blocked run never starves funded runs (CR-11).
        let resume_candidates: Vec<(i64, String, String, String, i64, i64)> = self
            .conn
            .prepare(
                "SELECT rq.id, rq.run_id, rq.task_id, rq.dispatch_id, rq.enqueued_at, d.epoch
                 FROM resume_queue rq
                 JOIN dispatches d ON d.id = rq.dispatch_id
                 JOIN tasks t ON t.id = rq.task_id
                 JOIN runs r ON r.id = rq.run_id
                 WHERE ?1 IS NULL AND r.state = 'active' AND d.state = 'active' AND d.slot_held = 0
                   AND t.state IN ('running', 'waiting_input') AND t.active_dispatch_id=d.id
                   AND t.agent_id != 'Taomni Built-in' AND r.lead_agent != 'Taomni Built-in'
                   AND NOT EXISTS (SELECT 1 FROM gates g WHERE g.target_id=t.id AND g.state!='approved')
                   AND NOT EXISTS (SELECT 1 FROM budget_blocks bb WHERE bb.task_id=t.id)
                   AND NOT EXISTS (
                       SELECT 1 FROM p3_ssh_executions se
                       WHERE se.task_id = t.id
                         AND (se.liveness != 'exited_reclaimed' OR (se.state = 'running' AND se.expires_at_ms <= ?2))
                   )
                 ORDER BY rq.id ASC",
            )
            .and_then(|mut s| {
                s.query_map(params![run, now], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("query resume queue failed", e))?;
        let resume_cutoff = resume_candidates.first().map_or(i64::MAX, |row| row.4);

        let ready_candidates: Vec<(String, String, String, String, i64, i64)> = self
            .conn
            .prepare(
                "SELECT t.id, t.run_id, t.agent_id, t.branch, t.attempt_count, t.revision
                 FROM tasks t
                 JOIN runs r ON r.id = t.run_id
                 LEFT JOIN run_fairness rf ON rf.run_id = t.run_id
                 WHERE r.state = 'active' AND t.state = 'ready'
                   AND NOT EXISTS (
                       SELECT 1 FROM gates g WHERE g.target_id = t.id AND g.state != 'approved'
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM budget_blocks bb WHERE bb.task_id = t.id
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM p3_ssh_executions se
                       WHERE se.task_id = t.id
                         AND (se.liveness != 'exited_reclaimed' OR (se.state = 'running' AND se.expires_at_ms <= ?3))
                   )
                   AND t.updated_at <= ?1
                   AND (
                       (?2 IS NULL
                           AND t.agent_id != 'Taomni Built-in'
                           AND r.lead_agent != 'Taomni Built-in'
                           AND COALESCE(json_extract(t.spec_json, '$.planOnly'), 0) != 1)
                       OR
                       (?2 IS NOT NULL
                           AND t.run_id = ?2
                           AND t.agent_id = 'Taomni Built-in'
                           AND r.lead_agent = 'Taomni Built-in')
                   )
                 ORDER BY COALESCE(rf.last_claimed_at, 0) ASC, t.ready_seq ASC, t.created_at ASC",
            )
            .and_then(|mut s| {
                s.query_map(params![resume_cutoff, run, now], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("query ready task failed", e))?;

        // In single-slot timeline (§4.2): queued ready task B claims before A resumes if B was already queued.
        for (task_id, run_id, agent_id, branch, attempt_count, revision) in ready_candidates {
            let attempt_seq = attempt_count + 1;
            let dispatch_id = format!("disp-{}", Uuid::new_v4().simple());
            if !self.reserve_dispatch_budget_if_configured(
                &run_id,
                &task_id,
                &dispatch_id,
                "turn-1",
                now,
            )? {
                continue;
            }
            let worktree_id = format!("wt-{}", Uuid::new_v4().simple());
            let grant_set_id = format!("grant-{}", Uuid::new_v4().simple());
            let updated = self
                .conn
                .execute(
                    "UPDATE tasks SET state = 'running', active_dispatch_id = ?2,
                     attempt_count = ?3, revision = revision + 1, updated_at = ?4
                     WHERE id = ?1 AND state = 'ready' AND revision = ?5",
                    params![task_id, dispatch_id, attempt_seq, now, revision],
                )
                .map_err(|e| store_err("claim task CAS failed", e))?;
            if updated == 0 {
                let _ = self.settle_dispatch_budgets(&dispatch_id, "cancelled", now);
                return Ok(None);
            }
            let fair_tick: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(last_claimed_at), 0) + 1 FROM run_fairness",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("fairness tick failed", e))?;
            self.conn
                .execute(
                    "INSERT INTO run_fairness(run_id, last_claimed_at) VALUES (?1, ?2)
                     ON CONFLICT(run_id) DO UPDATE SET last_claimed_at = excluded.last_claimed_at",
                    params![run_id, fair_tick],
                )
                .map_err(|e| store_err("update run fairness failed", e))?;
            self.conn
                .execute(
                    "INSERT INTO dispatches
                     (id, task_id, attempt_seq, agent_id, environment_id, worktree_id, grant_set_id,
                      epoch, state, submission, slot_held, created_at)
                     VALUES (?1, ?2, ?3, ?4, 'local', ?5, ?6, 1, 'starting', 'prepared', 1, ?7)",
                    params![
                        dispatch_id,
                        task_id,
                        attempt_seq,
                        agent_id,
                        worktree_id,
                        grant_set_id,
                        now
                    ],
                )
                .map_err(|e| store_err("insert dispatch failed", e))?;
            // R4-13: Mint authoritative stored grant for this dispatch so domain_auth never falls back to requested_scope!
            let task_scope_raw: String = self
                .conn
                .query_row(
                    "SELECT requested_scope_json FROM tasks WHERE id = ?1",
                    [&task_id],
                    |r| r.get(0),
                )
                .unwrap_or_else(|_| "[]".into());
            self.conn
                .execute(
                    "INSERT INTO grants
                     (id, run_id, dispatch_id, parent_grant_id, resource_version, actions_json,
                      labels_json, destinations_json, epoch, revoked_at, expires_at, created_at)
                     VALUES (?1, ?2, ?3, NULL, 'v1', ?4, '[\"public\",\"internal\"]',
                             '[\"local\",\"local:workspace\",\"local:desktop\",\"ssh:fixed-session\"]',
                             1, NULL, ?5, ?6)",
                    params![
                        grant_set_id,
                        run_id,
                        dispatch_id,
                        task_scope_raw,
                        now + 86_400_000,
                        now
                    ],
                )
                .map_err(|e| store_err("insert dispatch grant failed", e))?;
            if attempt_seq > 1 {
                // R5-05: New attempt taking over task invalidates prior consumer generation.
                let _ = self.rotate_mailbox_consumer(&task_id);
            }
            self.append_event(
                Some(&run_id),
                &dispatch_id,
                revision + 1,
                "dispatch.claimed",
                &json!({
                    "dispatchId": dispatch_id,
                    "taskId": task_id,
                    "attemptSeq": attempt_seq,
                    "branch": branch,
                    "slotHeld": true
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
            return Ok(Some(ClaimedDispatch {
                dispatch_id,
                task_id,
                run_id,
                attempt_seq,
                epoch: 1,
                resumed: false,
            }));
        }

        for (rq_id, run_id, task_id, dispatch_id, _, prev_epoch) in resume_candidates {
            let resume_turn = format!("resume-{}", prev_epoch + 1);
            if !self.reserve_dispatch_budget_if_configured(
                &run_id,
                &task_id,
                &dispatch_id,
                &resume_turn,
                now,
            )? {
                continue;
            }
            self.conn
                .execute("DELETE FROM resume_queue WHERE id = ?1", params![rq_id])
                .map_err(|e| store_err("dequeue resume failed", e))?;
            let updated = self
                .conn
                .execute(
                    "UPDATE dispatches SET slot_held = 1, epoch = epoch + 1 WHERE id = ?1 AND state = 'active' AND slot_held = 0",
                    params![dispatch_id],
                )
                .map_err(|e| store_err("re-acquire slot failed", e))?;
            if updated == 0 {
                let _ = self.settle_dispatch_budgets(&dispatch_id, "cancelled", now);
                return Ok(None);
            }
            self.conn
                .execute(
                    "UPDATE tasks SET state = 'running', revision = revision + 1, updated_at = ?2 WHERE id = ?1",
                    params![task_id, now],
                )
                .map_err(|e| store_err("resume task update failed", e))?;
            let (attempt_seq, epoch): (i64, i64) = self
                .conn
                .query_row(
                    "SELECT attempt_seq, epoch FROM dispatches WHERE id = ?1",
                    params![dispatch_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|e| store_err("read resumed dispatch failed", e))?;
            // R5-05: Resuming/reconnecting consumer bumps mailbox generation and releases unacked leases.
            let _ = self.rotate_mailbox_consumer(&task_id);
            let _ = self.rotate_mailbox_consumer(&dispatch_id);
            self.append_event(
                Some(&run_id),
                &dispatch_id,
                epoch,
                "dispatch.resumed",
                &json!({ "dispatchId": dispatch_id, "taskId": task_id, "epoch": epoch }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
            return Ok(Some(ClaimedDispatch {
                dispatch_id,
                task_id,
                run_id,
                attempt_seq,
                epoch,
                resumed: true,
            }));
        }

        Ok(None)
    }

    pub fn mark_dispatch_active(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        let changed = self
            .conn
            .execute(
                "UPDATE dispatches SET state = 'active', submission = 'accepted' WHERE id = ?1 AND state = 'starting'",
                params![dispatch_id],
            )
            .map_err(|e| store_err("mark dispatch active failed", e))?;
        if changed == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotStarting",
            ));
        }
        let (task_id, run_id): (String, String) = self
            .conn
            .query_row(
                "SELECT d.task_id, t.run_id FROM dispatches d JOIN tasks t ON t.id = d.task_id WHERE d.id = ?1",
                params![dispatch_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| store_err("lookup dispatch task failed", e))?;
        self.conn
            .execute(
                "UPDATE tasks SET retry_failure_streak = 0, updated_at = ?2 WHERE id = ?1",
                params![task_id, now],
            )
            .map_err(|e| store_err("reset failure streak failed", e))?;
        self.append_event(
            Some(&run_id),
            dispatch_id,
            1,
            "dispatch.active",
            &json!({ "dispatchId": dispatch_id, "taskId": task_id }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    pub fn record_submission(
        &mut self,
        dispatch_id: &str,
        submission: SubmissionState,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        let state_str = match submission {
            SubmissionState::Prepared => "prepared",
            SubmissionState::SentUnobserved => "sent_unobserved",
            SubmissionState::Accepted => "accepted",
            SubmissionState::ConfirmedNotSent => "confirmed_not_sent",
        };
        self.conn
            .execute(
                "UPDATE dispatches SET submission = ?2 WHERE id = ?1",
                params![dispatch_id, state_str],
            )
            .map_err(|e| store_err("record submission failed", e))?;
        self.append_event(
            None,
            dispatch_id,
            1,
            "dispatch.submission",
            &json!({ "dispatchId": dispatch_id, "submission": state_str }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    /// Confirmed start failure increments streak; 3rd consecutive failure trips circuit breaker.
    pub fn record_start_failure(
        &mut self,
        dispatch_id: &str,
        reason: &str,
        now: i64,
    ) -> Result<String, OrchestrationError> {
        let (task_id, run_id, streak): (String, String, i64) = self
            .conn
            .query_row(
                "SELECT d.task_id, t.run_id, t.retry_failure_streak
                 FROM dispatches d JOIN tasks t ON t.id = d.task_id
                 WHERE d.id = ?1 AND d.state = 'starting' AND d.submission != 'sent_unobserved'",
                params![dispatch_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup starting dispatch failed", e))?
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.cannotFailUnobservedOrActive",
                )
            })?;
        let permanent_block = matches!(
            reason,
            "orch.error.invalidRepoRoot"
                | "orch.error.pinnedRepoUnavailable"
                | "orch.error.pinnedCommitMissing"
                | "orch.error.unsupportedAgent"
                | "orch.error.builtInCannotSpawnExternalActor"
                | "orch.error.upstreamTaskNotCompleted"
                | "orch.error.upstreamDispatchNotSucceeded"
                | "orch.error.upstreamArtifactQuarantined"
                | "orch.error.upstreamArtifactMissing"
                | "orch.error.upstreamArtifactDispatchMismatch"
                | "orch.error.upstreamArtifactIncomplete"
                | "orch.error.upstreamArtifactInvalidRef"
                | "orch.error.upstreamArtifactRefMismatch"
        );
        let next_streak = streak + 1;
        let next_task_state = if permanent_block {
            "failed"
        } else if next_streak >= CIRCUIT_BREAKER_STREAK {
            "circuit_broken"
        } else {
            "ready"
        };
        let ready_seq = if next_task_state == "ready" {
            self.next_ready_seq()?
        } else {
            0
        };
        self.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', outcome = 'failed', slot_held = 0, settled_at = ?2 WHERE id = ?1",
                params![dispatch_id, now],
            )
            .map_err(|e| store_err("settle failed start dispatch", e))?;
        self.conn
            .execute(
                "UPDATE tasks SET state = ?2, active_dispatch_id = NULL, retry_failure_streak = ?3,
                 failure_reason = ?4, ready_seq = ?5, revision = revision + 1, updated_at = ?6
                 WHERE id = ?1",
                params![
                    task_id,
                    next_task_state,
                    next_streak,
                    reason,
                    ready_seq,
                    now
                ],
            )
            .map_err(|e| store_err("update task after start failure", e))?;
        self.append_event(
            Some(&run_id),
            &task_id,
            next_streak,
            if next_task_state == "circuit_broken" {
                "task.circuit_broken"
            } else {
                "task.start_failed"
            },
            &json!({ "taskId": task_id, "dispatchId": dispatch_id, "streak": next_streak, "reason": reason }),
            now,
        ).map_err(|e| store_msg_err(&e))?;
        let _ = self.settle_dispatch_budgets(dispatch_id, "cancelled", now);
        Ok(next_task_state.to_string())
    }

    /// Step 1 of O2 settlement: accept worker report, freeze actions, enter `stopping`.
    pub fn worker_done(
        &mut self,
        params: &WorkerDoneParams,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        let expected_rev: i64 = params.revision.parse().map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRevision")
        })?;
        let row: Option<(String, String, i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT d.state, t.run_id, t.revision, t.active_dispatch_id
                 FROM dispatches d JOIN tasks t ON t.id = d.task_id
                 WHERE d.id = ?1 AND d.task_id = ?2",
                params![params.dispatch_id, params.task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| store_err("worker_done lookup failed", e))?;
        let Some((disp_state, run_id, current_rev, active_disp)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.dispatchNotFound",
            ));
        };
        if disp_state == "fenced" || active_disp.as_deref() != Some(params.dispatch_id.as_str()) {
            return Err(OrchestrationError::new(
                ErrorCode::DispatchFenced,
                false,
                "orch.error.dispatchFenced",
            ));
        }
        if current_rev != expected_rev {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleRevision",
            ));
        }
        let outcome_str = match params.outcome {
            WorkerOutcome::Succeeded => "succeeded",
            WorkerOutcome::Failed => "failed",
        };
        self.conn
            .execute(
                "UPDATE dispatches SET state = 'stopping', outcome = ?2, evidence_refs_json = ?3 WHERE id = ?1",
                params![
                    params.dispatch_id,
                    outcome_str,
                    serde_json::to_string(&params.evidence_refs).unwrap_or_else(|_| "[]".into())
                ],
            )
            .map_err(|e| store_err("update dispatch stopping failed", e))?;
        self.conn
            .execute(
                "UPDATE tasks SET revision = revision + 1, updated_at = ?2 WHERE id = ?1",
                params![params.task_id, now],
            )
            .map_err(|e| store_err("bump task rev on worker_done", e))?;
        let receipt = json!({
            "status": "reportAccepted",
            "taskId": params.task_id,
            "dispatchId": params.dispatch_id,
            "outcome": outcome_str
        });
        let seq = self
            .append_event(
                Some(&run_id),
                &params.dispatch_id,
                current_rev + 1,
                "dispatch.stopping",
                &receipt,
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((receipt, seq))
    }

    /// Step 2 of O2 settlement: atomic transaction settling dispatch, task, and promoting dependents.
    pub fn confirm_stop(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<(Vec<String>, u64), OrchestrationError> {
        let row: Option<(String, String, String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT d.task_id, t.run_id, d.state, d.outcome
                 FROM dispatches d JOIN tasks t ON t.id = d.task_id
                 WHERE d.id = ?1",
                params![dispatch_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| store_err("confirm_stop lookup failed", e))?;
        let Some((task_id, run_id, disp_state, outcome)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.dispatchNotFound",
            ));
        };
        if disp_state != "stopping" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotStopping",
            ));
        }
        let unknown_effects: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM effects WHERE dispatch_id = ?1 AND state = 'unknown'",
                params![dispatch_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check unknown effects failed", e))?;
        if unknown_effects > 0 {
            return Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.effectUnknown",
            ));
        }

        let final_task_state = match outcome.as_deref() {
            Some("succeeded") => "completed",
            Some("cancelled") => "cancelled",
            _ => "failed",
        };

        self.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', slot_held = 0, settled_at = ?2 WHERE id = ?1",
                params![dispatch_id, now],
            )
            .map_err(|e| store_err("settle dispatch failed", e))?;
        self.conn
            .execute(
                "DELETE FROM resume_queue WHERE dispatch_id = ?1",
                params![dispatch_id],
            )
            .map_err(|e| store_err("clear resume queue on settle", e))?;
        self.conn
            .execute(
                "UPDATE tasks SET state = ?2, active_dispatch_id = NULL, revision = revision + 1, updated_at = ?3
                 WHERE id = ?1 AND active_dispatch_id = ?4",
                params![task_id, final_task_state, now, dispatch_id],
            )
            .map_err(|e| store_err("settle task failed", e))?;

        let mut promoted = Vec::new();
        if final_task_state == "completed" {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT DISTINCT td.task_id FROM task_deps td
                     JOIN tasks t ON t.id = td.task_id
                     WHERE td.depends_on_task_id = ?1 AND t.state IN ('pending','blocked_dependency')",
                )
                .map_err(|e| store_err("prepare dependent lookup", e))?;
            let candidates: Vec<String> = stmt
                .query_map(params![task_id], |r| r.get(0))
                .map_err(|e| store_err("query dependents failed", e))?
                .filter_map(Result::ok)
                .collect();
            drop(stmt);
            for cand in candidates {
                let remaining: i64 = self
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM task_deps td
                         JOIN tasks dep ON dep.id = td.depends_on_task_id
                         WHERE td.task_id = ?1 AND dep.state != 'completed'",
                        params![cand],
                        |r| r.get(0),
                    )
                    .map_err(|e| store_err("check remaining deps failed", e))?;
                if remaining == 0 {
                    let ready_seq = self.next_ready_seq()?;
                    self.conn
                        .execute(
                            "UPDATE tasks SET state = 'ready', ready_seq = ?2, revision = revision + 1, updated_at = ?3
                             WHERE id = ?1 AND state IN ('pending','blocked_dependency')",
                            params![cand, ready_seq, now],
                        )
                        .map_err(|e| store_err("promote dependent task failed", e))?;
                    self.append_event(
                        Some(&run_id),
                        &cand,
                        1,
                        "task.ready",
                        &json!({ "taskId": cand, "unlockedBy": task_id }),
                        now,
                    )
                    .map_err(|e| store_msg_err(&e))?;
                    promoted.push(cand);
                }
            }
        } else if final_task_state == "failed" {
            self.conn
                .execute(
                    "UPDATE tasks SET state = 'blocked_dependency', revision = revision + 1, updated_at = ?2
                     WHERE state = 'pending' AND id IN (SELECT task_id FROM task_deps WHERE depends_on_task_id = ?1)",
                    params![task_id, now],
                )
                .map_err(|e| store_err("block dependents on failure", e))?;
        }

        let budget_outcome = if final_task_state == "cancelled" {
            "cancelled"
        } else {
            "settled"
        };
        let _ = self.settle_dispatch_budgets(dispatch_id, budget_outcome, now);
        let seq = self
            .append_event(
                Some(&run_id),
                dispatch_id,
                2,
                "dispatch.settled",
                &json!({
                    "dispatchId": dispatch_id,
                    "taskId": task_id,
                    "taskState": final_task_state,
                    "promotedTasks": promoted
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((promoted, seq))
    }

    pub fn cancel_task(&mut self, task_id: &str, now: i64) -> Result<u64, OrchestrationError> {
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
        let children = self.conn.prepare("SELECT id FROM tasks WHERE parent_task_id=?1 AND state NOT IN ('completed','cancelled')")
            .and_then(|mut s| s.query_map([task_id], |r| r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>())
            .map_err(|e| store_err("cancel children",e))?;
        for child in children {
            self.cancel_task(&child, now)?;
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
            self.conn
                .execute(
                    "UPDATE tasks SET state = 'cancelled', revision = revision + 1, updated_at = ?2 WHERE id = ?1",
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
