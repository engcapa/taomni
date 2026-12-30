//! Per-turn reservation and finalization within the caller's funding transaction.
use super::budget_store::{BudgetReservationReceipt, invalid_ledger, parse_nano};
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::json;

impl OrchestrationStore {
    /// Atomically reserve budget for `(scope_key, dispatch_id, turn_id)` before dispatch or resume.
    pub fn reserve_budget_turn(
        &mut self,
        scope_key: &str,
        dispatch_id: &str,
        turn_id: &str,
        estimated_nano: Option<u128>,
        strict_budget: bool,
        now: i64,
    ) -> Result<BudgetReservationReceipt, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.reserve_budget_turn(
                    scope_key,
                    dispatch_id,
                    turn_id,
                    estimated_nano,
                    strict_budget,
                    now,
                )
            });
        }
        let Some(est) = estimated_nano.filter(|n| *n > 0) else {
            // An aggregate policy is still a limit in reserve mode. Missing
            // or zero estimates are not free authorization.
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.strictBudgetUnbounded",
            ));
        };
        super::budget_cycles::restricted::reservation(
            self,
            scope_key,
            dispatch_id,
            turn_id,
            est,
            now,
        )?;
        let _ = strict_budget; // Strict native enforcement is validated at launch.
        // Idempotent replay on existing `(scope_key, dispatch_id, turn_id)` — never double-charges!
        let existing: Option<(String, String, Option<i64>)> = self
            .conn
            .query_row(
                "SELECT reserved_nano, state, reset_at_ms FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![scope_key, dispatch_id, turn_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("check existing reservation", e))?;
        let status = self.query_budget_status(scope_key)?;
        if status.reset_at_ms.is_some_and(|deadline| deadline <= now) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.budgetResetRequired",
            ));
        }
        if status.previous_period_unresolved {
            return Err(super::budget_cycles::history_unresolved());
        }
        if let Some((prev_res, prev_state, previous_reset)) = existing {
            if previous_reset != status.reset_at_ms
                && !self
                    .closed_budget_periods(scope_key, status.reset_at_ms)?
                    .is_empty()
            {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.budgetReservationConsumed",
                ));
            }
            if prev_state == "reserved" && parse_nano(&prev_res)? == est {
                if parse_nano(&status.total_committed_nano)? > parse_nano(&status.limit_nano)? {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.budgetExceeded",
                    ));
                }
                return Ok(BudgetReservationReceipt {
                    scope_key: scope_key.into(),
                    dispatch_id: dispatch_id.into(),
                    turn_id: turn_id.into(),
                    reserved_nano: prev_res,
                    newly_warned_80: false,
                    idempotent_replay: true,
                });
            }
            if prev_state != "released" {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.budgetReservationConsumed",
                ));
            }
        }

        let limit = parse_nano(&status.limit_nano)?;
        let committed = parse_nano(&status.total_committed_nano)?;
        let projected = committed.checked_add(est);
        if projected.is_none_or(|n| n > limit) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.budgetExceeded",
            )
            .with_details(json!({
                "scopeKey": scope_key,
                "limitNano": status.limit_nano,
                "committedNano": status.total_committed_nano,
                "requestedNano": est.to_string()
            })));
        }

        self.conn
            .execute(
                "INSERT INTO budget_reservations
                 (scope_key, dispatch_id, turn_id, limit_nano, reserved_nano, settled_nano, state, reset_at_ms, warned_80, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, 'reserved', ?6, 0, ?7)
                 ON CONFLICT(scope_key,dispatch_id,turn_id) DO UPDATE SET
                   limit_nano=excluded.limit_nano,reserved_nano=excluded.reserved_nano,
                   settled_nano=NULL,state='reserved',reset_at_ms=excluded.reset_at_ms,updated_at_ms=excluded.updated_at_ms
                 WHERE budget_reservations.state='released'",
                params![
                    scope_key,
                    dispatch_id,
                    turn_id,
                    status.limit_nano,
                    est.to_string(),
                    status.reset_at_ms,
                    now
                ],
            )
            .map_err(|e| store_err("insert budget reservation", e))?;

        let newly_warned_80 =
            self.publish_budget_warning(&status, projected.ok_or_else(invalid_ledger)?, now)?;
        Ok(BudgetReservationReceipt {
            scope_key: scope_key.into(),
            dispatch_id: dispatch_id.into(),
            turn_id: turn_id.into(),
            reserved_nano: est.to_string(),
            newly_warned_80,
            idempotent_replay: false,
        })
    }

    /// Settle, release (cancelled), or freeze (`unknown`) a reserved turn idempotently.
    pub fn settle_budget_turn(
        &mut self,
        scope_key: &str,
        dispatch_id: &str,
        turn_id: &str,
        actual_nano: u128,
        outcome: &str, // "settled" | "unknown" | "cancelled"
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.settle_budget_turn(scope_key, dispatch_id, turn_id, actual_nano, outcome, now)
            });
        }
        let changed =
            self.apply_budget_turn(scope_key, dispatch_id, turn_id, actual_nano, outcome, now)?;
        if changed {
            self.check_budget_warning(scope_key, now)?;
        }
        Ok(changed)
    }

    // Multi-turn settlement checks each affected policy once after the batch.
    pub(super) fn apply_budget_turn(
        &mut self,
        scope_key: &str,
        dispatch_id: &str,
        turn_id: &str,
        actual_nano: u128,
        outcome: &str,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let cur: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT state,reserved_nano FROM budget_reservations
             WHERE scope_key=?1 AND dispatch_id=?2 AND turn_id=?3",
                params![scope_key, dispatch_id, turn_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup budget turn", e))?;
        let Some((state, reserved)) = cur else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.budgetTurnNotFound",
            ));
        };
        // Duplicate settlement on already terminal state is an idempotent no-op (never double-charges!).
        if state == "settled" || state == "released" {
            return Ok(false);
        }
        let (next_state, settled_val) = match outcome {
            "settled" => ("settled", Some(actual_nano.to_string())),
            "unknown" => ("unknown", None),
            "cancelled" => ("released", Some("0".to_string())),
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidBudgetOutcome",
                ));
            }
        };
        let retained = if next_state == "unknown" {
            parse_nano(&reserved)?.max(actual_nano).to_string()
        } else {
            reserved
        };
        self.conn
            .execute(
                "UPDATE budget_reservations SET state = ?4, settled_nano = ?5, updated_at_ms = ?6, reserved_nano=?7
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![
                    scope_key,
                    dispatch_id,
                    turn_id,
                    next_state,
                    settled_val,
                    now,
                    retained
                ],
            )
            .map_err(|e| store_err("update budget turn", e))?;
        if matches!(next_state, "settled" | "released") {
            self.conn
                .execute(
                    "DELETE FROM budget_blocks WHERE scope_key = ?1",
                    [scope_key],
                )
                .map_err(|e| store_err("wake budget waiters", e))?;
        }
        let _ = self
            .append_event(
                None,
                scope_key,
                1,
                "budget.turn_updated",
                &json!({ "scopeKey": scope_key, "dispatchId": dispatch_id, "turnId": turn_id, "state": next_state }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok(true)
    }
}
