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
        let _ = self.settle_dispatch_budgets(dispatch_id, "unknown", now);
        self.append_event(
            None,
            dispatch_id,
            1,
            "dispatch.fenced",
            &json!({ "dispatchId": dispatch_id, "fencedAt": now }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    pub fn retry_task(&mut self, task_id: &str, now: i64) -> Result<u64, OrchestrationError> {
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
        let frozen: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN runs r ON r.id=t.run_id WHERE t.id=?1 AND r.state='frozen')",[task_id],|r|r.get(0),
        ).map_err(|e|store_err("retry run authorization",e))?;
        if frozen {
            return Err(OrchestrationError::new(
                ErrorCode::ProfileChanged,
                false,
                "orch.error.restoreReauthorizationRequired",
            ));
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
}
