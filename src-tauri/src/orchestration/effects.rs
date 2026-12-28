//! External effect outbox, audit logging, and crash recovery reconciliation (§4.3, §4.5 / TASK-08).

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EffectState {
    Prepared,
    Dispatched,
    Confirmed,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectIntent {
    pub operation_id: String,
    pub run_id: String,
    pub task_id: String,
    pub dispatch_id: String,
    pub request_id: String,
    pub kind: String,
    pub target_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecoverySummary {
    pub voided_prepared: usize,
    pub marked_unknown: usize,
    pub active_unknown: usize,
}

impl OrchestrationStore {
    /// Record high-risk audit + prepared intent atomically before any external I/O (§4.3).
    pub fn prepare_effect(
        &mut self,
        actor: &str,
        policy: &str,
        intent: &EffectIntent,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "INSERT INTO audit_log(operation_id, actor, policy, decision, result, created_at)
                 VALUES (?1, ?2, ?3, 'intent_prepared', 'pending', ?4)",
                params![intent.operation_id, actor, policy, now],
            )
            .map_err(|e| store_err("audit log insert failed", e))?;
        self.conn
            .execute(
                "INSERT INTO effects
                 (operation_id, run_id, task_id, dispatch_id, request_id, kind, target_ref, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'prepared', ?8, ?8)",
                params![
                    intent.operation_id,
                    intent.run_id,
                    intent.task_id,
                    intent.dispatch_id,
                    intent.request_id,
                    intent.kind,
                    intent.target_ref,
                    now
                ],
            )
            .map_err(|e| store_err("insert effect intent failed", e))?;
        Ok(())
    }

    pub fn mark_effect_dispatched(
        &mut self,
        operation_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let changed = self
            .conn
            .execute(
                "UPDATE effects SET state = 'dispatched', updated_at = ?2 WHERE operation_id = ?1 AND state = 'prepared'",
                params![operation_id, now],
            )
            .map_err(|e| store_err("mark effect dispatched failed", e))?;
        if changed == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.effectNotPrepared",
            ));
        }
        Ok(())
    }

    pub fn settle_effect(
        &mut self,
        operation_id: &str,
        state: EffectState,
        external_ref: Option<&str>,
        evidence_ref: Option<&str>,
        reconciled_by: Option<&str>,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        let state_str = match state {
            EffectState::Confirmed => "confirmed",
            EffectState::Failed => "failed",
            EffectState::Unknown => "unknown",
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidEffectTerminalState",
                ));
            }
        };
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT run_id FROM effects WHERE operation_id = ?1",
                params![operation_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup effect failed", e))?;
        let Some(run_id) = existing else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.effectNotFound",
            ));
        };
        self.conn
            .execute(
                "UPDATE effects SET state = ?2, external_ref = COALESCE(?3, external_ref),
                 evidence_ref = COALESCE(?4, evidence_ref), reconciled_by = COALESCE(?5, reconciled_by),
                 reconciled_at = CASE WHEN ?5 IS NOT NULL THEN ?6 ELSE reconciled_at END,
                 updated_at = ?6 WHERE operation_id = ?1",
                params![operation_id, state_str, external_ref, evidence_ref, reconciled_by, now],
            )
            .map_err(|e| store_err("settle effect failed", e))?;
        self.append_event(
            Some(&run_id),
            operation_id,
            1,
            "effect.updated",
            &json!({
                "operationId": operation_id,
                "state": state_str,
                "externalRef": external_ref,
                "reconciledBy": reconciled_by
            }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    /// Crash recovery scan (§4.3): `prepared` can be voided/failed; `dispatched` becomes `unknown` (never replayed!).
    pub fn reconcile(
        &mut self,
        task: &str,
        operation: &str,
        confirmed: bool,
        actor: &str,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.reconcile(task, operation, confirmed, actor, now));
        }
        let valid:bool=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM effects WHERE task_id=?1 AND operation_id=?2 AND state='unknown')",
            params![task,operation],|r|r.get(0)).map_err(|e|store_err("effect target",e))?;
        if !valid {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.staleEffect",
            ));
        }
        self.reconcile_mcp_receipt(operation, confirmed, now)?;
        let seq = self.settle_effect(
            operation,
            if confirmed {
                EffectState::Confirmed
            } else {
                EffectState::Failed
            },
            None,
            None,
            Some(actor),
            now,
        )?;
        let dispatch_id: Option<String> = self
            .conn
            .query_row(
                "SELECT dispatch_id FROM effects WHERE task_id = ?1 AND operation_id = ?2",
                params![task, operation],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup effect dispatch", e))?;
        if let Some(did) = dispatch_id {
            let outcome = if confirmed { "settled" } else { "cancelled" };
            self.settle_dispatch_budgets(&did, outcome, now)?;
        }
        self.conn.execute("UPDATE tasks SET failure_reason=NULL, revision=revision+1,updated_at=?2 WHERE id=?1 AND failure_reason='EFFECT_UNKNOWN' AND NOT EXISTS(SELECT 1 FROM effects WHERE task_id=?1 AND state='unknown')",params![task,now])
            .map_err(|e|store_err("effect reconciled",e))?;
        Ok(seq)
    }

    pub fn recover_unsettled_effects(
        &mut self,
        now: i64,
    ) -> Result<RecoverySummary, OrchestrationError> {
        let voided_prepared = self
            .conn
            .execute(
                "UPDATE effects SET state = 'failed', evidence_ref = 'crash_before_dispatch', updated_at = ?1
                 WHERE state = 'prepared'",
                params![now],
            )
            .map_err(|e| store_err("void prepared effects failed", e))?;
        let marked_unknown = self
            .conn
            .execute(
                "UPDATE effects SET state = 'unknown', evidence_ref = 'crash_after_dispatch', updated_at = ?1
                 WHERE state = 'dispatched'",
                params![now],
            )
            .map_err(|e| store_err("mark dispatched effects unknown failed", e))?;
        self.conn.execute(
            "UPDATE external_mcp_write_ops SET state = 'unknown',content_text='', error_message = 'crash_while_in_flight', updated_at_ms = ?1
             WHERE state = 'in_flight'",
            params![now],
        ).map_err(|e|store_err("recover interrupted MCP write",e))?;
        self.conn
            .execute(
                "UPDATE external_mcp_write_ops SET content_text='' WHERE approval_id IN
            (SELECT id FROM approvals WHERE expires_at<=?1)",
                [now],
            )
            .map_err(|e| store_err("purge expired MCP writes", e))?;
        let active_unknown: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM effects WHERE state = 'unknown'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| store_err("count unknown effects failed", e))?;
        Ok(RecoverySummary {
            voided_prepared,
            marked_unknown,
            active_unknown: active_unknown as usize,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_recovery_voids_prepared_and_marks_dispatched_unknown_without_replay() {
        let mut store = OrchestrationStore::open_in_memory("gen-eff").unwrap();
        let make_intent = |op: &str| EffectIntent {
            operation_id: op.into(),
            run_id: "run-1".into(),
            task_id: "task-1".into(),
            dispatch_id: "disp-1".into(),
            request_id: format!("req-{op}"),
            kind: "github.publish".into(),
            target_ref: "repo/main".into(),
        };
        store
            .prepare_effect("worker-1", "supervised", &make_intent("op-prep"), 1_000)
            .unwrap();
        store
            .prepare_effect("worker-1", "supervised", &make_intent("op-disp"), 1_010)
            .unwrap();
        store.mark_effect_dispatched("op-disp", 1_020).unwrap();

        let summary = store.recover_unsettled_effects(2_000).unwrap();
        assert_eq!(summary.voided_prepared, 1);
        assert_eq!(summary.marked_unknown, 1);
        assert_eq!(summary.active_unknown, 1);

        // Manual reconciliation resolves unknown.
        store
            .settle_effect(
                "op-disp",
                EffectState::Confirmed,
                Some("release-v1"),
                Some("verified-on-remote"),
                Some("human"),
                3_000,
            )
            .unwrap();
        let summary2 = store.recover_unsettled_effects(4_000).unwrap();
        assert_eq!(summary2.active_unknown, 0);
    }
}
