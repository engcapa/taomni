//! Read-only evidence for a failed direct child without a worker report.
//! The reason is compared in the store, never included in the MCP response.
use super::{Attempt, Child, Result, denied};
use crate::orchestration::dispatch::start_failure_state;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(super) struct Window<'a> {
    pub(super) run: &'a str,
    pub(super) generation: &'a str,
    pub(super) claim_seq: i64,
    pub(super) terminal_seq: i64,
    pub(super) settled: i64,
}

impl Window<'_> {
    // The ordered timeline has already checked both IDs, revision, outcome,
    // settlement time and (for a supervisor exit) confirmedExited.
    pub(super) fn verify(
        &self,
        db: &Connection,
        child: &Child,
        attempt: &Attempt,
        kind: &str,
        body: &Value,
    ) -> Result<()> {
        if self.claim_seq < 1 || self.claim_seq >= self.terminal_seq {
            return Err(denied());
        }
        let (reason, streak, active) = match kind {
            "task.start_failed" => {
                let reason = body["reason"].as_str().ok_or_else(denied)?;
                let streak = body["streak"].as_i64().ok_or_else(denied)?;
                if body.as_object().is_none_or(|obj| obj.len() != 4)
                    || start_failure_state(reason, streak) != "failed"
                {
                    return Err(denied());
                }
                (reason, streak, false)
            }
            "dispatch.failed" | "dispatch.auth_required" => {
                let stop = body["stopReason"].as_str().ok_or_else(denied)?;
                let reason = if kind == "dispatch.auth_required" {
                    "AUTH_REQUIRED"
                } else {
                    stop
                };
                if body.as_object().is_none_or(|obj| obj.len() != 7)
                    || stop.trim().is_empty()
                    || body["failureReason"] != reason
                    || !body["fullyPreserved"].is_boolean()
                {
                    return Err(denied());
                }
                (reason, 0, true)
            }
            // Exiting without worker.done does not prove a known failure.
            _ => return Err(denied()),
        };
        let matches_task: bool = db
            .query_row(
                "SELECT EXISTS(
                SELECT 1 FROM tasks t JOIN dispatches d ON d.task_id=t.id
                JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
                WHERE t.id=?1 AND t.run_id=?2 AND t.agent_id=?3 AND t.attempt_count=?4
                  AND t.state='failed' AND t.active_dispatch_id IS NULL AND t.updated_at=?5
                  AND t.failure_reason=?6 AND t.retry_failure_streak=?7
                  AND d.id=?8 AND d.attempt_seq=t.attempt_count
                  AND g.revoked_at BETWEEN d.created_at AND d.settled_at
                  AND CASE WHEN ?9 THEN d.submission='accepted'
                           ELSE d.submission IN ('prepared','confirmed_not_sent') END)",
                params![
                    child.id,
                    self.run,
                    child.agent,
                    child.attempt,
                    self.settled,
                    reason,
                    streak,
                    attempt.id,
                    active
                ],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        if !matches_task {
            return Err(denied());
        }
        // A failed launch cannot have entered active. A confirmed actor exit
        // needs exactly one matching activation, even within one millisecond.
        let activation = json!({"dispatchId":attempt.id,"taskId":child.id});
        let valid: bool = db
            .query_row(
                "SELECT count(*)=?3 AND count(CASE WHEN run_id=?4 AND revision=1
                    AND seq>?5 AND seq<?6 AND created_at BETWEEN ?7 AND ?8
                    AND projection_json=?9 THEN 1 END)=?3
             FROM events WHERE generation=?1 AND entity_id=?2 AND event_type='dispatch.active'",
                params![
                    self.generation,
                    attempt.id,
                    active,
                    self.run,
                    self.claim_seq,
                    self.terminal_seq,
                    attempt.created,
                    self.settled,
                    activation.to_string()
                ],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        valid.then_some(()).ok_or_else(denied)
    }
}
