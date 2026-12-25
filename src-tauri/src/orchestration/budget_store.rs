//! Persistent SQLite budget ledger & pre-dispatch reservation (§8.2 / T1, T8 / TASK-21a).
//!
//! Tracks budgets across `(account, source, env, run, resetAt)` via `scope_key`, atomically
//! reserving per `(dispatch_id, turn_id)` before dispatch/resume, emitting a one-time 80% warning,
//! pausing on over-limit or strict unbounded turns, preserving `unknown` outcome reservations until
//! reconciled, and guaranteeing idempotent settlement across retries & restarts.

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

const POLICY_KEY: &str = "__policy__";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetScopeStatus {
    pub scope_key: String,
    pub limit_nano: String,
    pub settled_nano: String,
    pub reserved_nano: String,
    pub unknown_nano: String,
    pub total_committed_nano: String,
    pub utilization_pct: u32,
    pub warned_80: bool,
    pub blocked: bool,
    pub reset_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetReservationReceipt {
    pub scope_key: String,
    pub dispatch_id: String,
    pub turn_id: String,
    pub reserved_nano: String,
    pub newly_warned_80: bool,
    pub idempotent_replay: bool,
}

pub fn build_budget_scope_key(
    account: &str,
    source: &str,
    env: &str,
    run_id: &str,
    reset_at_ms: Option<i64>,
) -> String {
    format!(
        "acct:{account}|src:{source}|env:{env}|run:{run_id}|reset:{}",
        reset_at_ms
            .map(|v| v.to_string())
            .unwrap_or_else(|| "none".into())
    )
}

fn parse_nano(s: &str) -> u128 {
    s.parse::<u128>().unwrap_or(0)
}

impl OrchestrationStore {
    /// Persist or update the budget ceiling for a `scope_key`.
    pub fn set_budget_policy(
        &mut self,
        scope_key: &str,
        limit_nano: u128,
        reset_at_ms: Option<i64>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "INSERT INTO budget_reservations
                 (scope_key, dispatch_id, turn_id, limit_nano, reserved_nano, settled_nano, state, reset_at_ms, warned_80, updated_at_ms)
                 VALUES (?1, ?2, ?2, ?3, '0', '0', 'policy', ?4, 0, ?5)
                 ON CONFLICT(scope_key, dispatch_id, turn_id) DO UPDATE SET
                   limit_nano = excluded.limit_nano,
                   reset_at_ms = excluded.reset_at_ms,
                   updated_at_ms = excluded.updated_at_ms",
                params![scope_key, POLICY_KEY, limit_nano.to_string(), reset_at_ms, now],
            )
            .map_err(|e| store_err("set budget policy", e))?;
        Ok(())
    }

    /// Compute persistent budget utilization across `settled`, `reserved`, and `unknown` rows.
    pub fn query_budget_status(
        &self,
        scope_key: &str,
    ) -> Result<BudgetScopeStatus, OrchestrationError> {
        let policy: Option<(String, Option<i64>, i64)> = self
            .conn
            .query_row(
                "SELECT limit_nano, reset_at_ms, warned_80 FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2",
                params![scope_key, POLICY_KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("query budget policy", e))?;
        let Some((limit_s, reset_at_ms, warned_i)) = policy else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.budgetScopeNotFound",
            ));
        };
        let limit = parse_nano(&limit_s);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT state, reserved_nano, settled_nano FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id != ?2",
            )
            .map_err(|e| store_err("prepare budget sum", e))?;
        let rows: Vec<(String, String, Option<String>)> = stmt
            .query_map(params![scope_key, POLICY_KEY], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| store_err("query budget rows", e))?
            .filter_map(Result::ok)
            .collect();

        let mut settled = 0u128;
        let mut reserved = 0u128;
        let mut unknown = 0u128;
        for (st, res_s, set_s) in rows {
            match st.as_str() {
                "settled" => {
                    settled = settled.saturating_add(parse_nano(set_s.as_deref().unwrap_or("0")))
                }
                "reserved" => reserved = reserved.saturating_add(parse_nano(&res_s)),
                "unknown" => unknown = unknown.saturating_add(parse_nano(&res_s)),
                _ => {}
            }
        }
        let committed = settled.saturating_add(reserved).saturating_add(unknown);
        let pct = if limit == 0 {
            100
        } else {
            ((committed.saturating_mul(100)) / limit).min(u32::MAX as u128) as u32
        };
        Ok(BudgetScopeStatus {
            scope_key: scope_key.to_string(),
            limit_nano: limit.to_string(),
            settled_nano: settled.to_string(),
            reserved_nano: reserved.to_string(),
            unknown_nano: unknown.to_string(),
            total_committed_nano: committed.to_string(),
            utilization_pct: pct,
            warned_80: warned_i != 0,
            blocked: committed >= limit,
            reset_at_ms,
        })
    }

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
        let Some(est) = estimated_nano else {
            if strict_budget {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.strictBudgetUnbounded",
                ));
            }
            return Ok(BudgetReservationReceipt {
                scope_key: scope_key.into(),
                dispatch_id: dispatch_id.into(),
                turn_id: turn_id.into(),
                reserved_nano: "0".into(),
                newly_warned_80: false,
                idempotent_replay: false,
            });
        };

        // Idempotent replay on existing `(scope_key, dispatch_id, turn_id)` — never double-charges!
        let existing: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT reserved_nano, state FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![scope_key, dispatch_id, turn_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("check existing reservation", e))?;
        if let Some((prev_res, prev_state)) = existing {
            if prev_state != "released" {
                return Ok(BudgetReservationReceipt {
                    scope_key: scope_key.into(),
                    dispatch_id: dispatch_id.into(),
                    turn_id: turn_id.into(),
                    reserved_nano: prev_res,
                    newly_warned_80: false,
                    idempotent_replay: true,
                });
            }
        }

        let status = self.query_budget_status(scope_key)?;
        let limit = parse_nano(&status.limit_nano);
        let committed = parse_nano(&status.total_committed_nano);
        let projected = committed.saturating_add(est);
        if projected > limit {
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
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, 'reserved', ?6, 0, ?7)",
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

        let newly_warned_80 = !status.warned_80
            && limit > 0
            && projected.saturating_mul(100) >= limit.saturating_mul(80);
        if newly_warned_80 {
            self.conn
                .execute(
                    "UPDATE budget_reservations SET warned_80 = 1, updated_at_ms = ?3
                     WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2",
                    params![scope_key, POLICY_KEY, now],
                )
                .map_err(|e| store_err("mark budget warned_80", e))?;
            let _ = self.append_event(
                None,
                scope_key,
                1,
                "budget.warning_80",
                &json!({ "scopeKey": scope_key, "projectedNano": projected.to_string(), "limitNano": status.limit_nano }),
                now,
            );
        }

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
        let cur: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![scope_key, dispatch_id, turn_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup budget turn", e))?;
        let Some(state) = cur else {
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
        self.conn
            .execute(
                "UPDATE budget_reservations SET state = ?4, settled_nano = ?5, updated_at_ms = ?6
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![
                    scope_key,
                    dispatch_id,
                    turn_id,
                    next_state,
                    settled_val,
                    now
                ],
            )
            .map_err(|e| store_err("update budget turn", e))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_budget_enforces_80_once_strict_unbounded_unknown_retention_and_reopen_idempotency()
     {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("budget.db");
        let scope =
            build_budget_scope_key("acct-1", "claude", "local", "run-1", Some(1_900_000_000));
        {
            let mut store = OrchestrationStore::open(&db, "gen-b").unwrap();
            store
                .set_budget_policy(&scope, 1_000, Some(1_900_000_000), 1_000)
                .unwrap();

            // Strict unbounded turn rejected immediately!
            assert_eq!(
                store
                    .reserve_budget_turn(&scope, "d1", "t0", None, true, 1_010)
                    .unwrap_err()
                    .code,
                ErrorCode::ScopeDenied
            );

            // Reserve 850 -> triggers 80% warning ONCE.
            let r1 = store
                .reserve_budget_turn(&scope, "d1", "t1", Some(850), true, 1_020)
                .unwrap();
            assert!(r1.newly_warned_80);
            assert!(!r1.idempotent_replay);

            // Re-reserving same (dispatch, turn) is idempotent replay — never double-charges!
            let r1_dup = store
                .reserve_budget_turn(&scope, "d1", "t1", Some(850), true, 1_025)
                .unwrap();
            assert!(r1_dup.idempotent_replay);
            assert!(!r1_dup.newly_warned_80);

            // Exceeding ceiling (850 + 200 > 1000) blocked!
            assert_eq!(
                store
                    .reserve_budget_turn(&scope, "d2", "t1", Some(200), true, 1_030)
                    .unwrap_err()
                    .code,
                ErrorCode::ScopeDenied
            );

            // Unknown outcome retains reservation across restart!
            assert!(
                store
                    .settle_budget_turn(&scope, "d1", "t1", 0, "unknown", 1_040)
                    .unwrap()
            );
        }

        // Reopen DB from disk: unknown 850 still held, warned_80 still true!
        let mut reopened = OrchestrationStore::open(&db, "gen-b").unwrap();
        let st = reopened.query_budget_status(&scope).unwrap();
        assert_eq!(st.unknown_nano, "850");
        assert!(st.warned_80);

        // Reconcile unknown -> settled at 500; duplicate settle is no-op!
        assert!(
            reopened
                .settle_budget_turn(&scope, "d1", "t1", 500, "settled", 2_000)
                .unwrap()
        );
        assert!(
            !reopened
                .settle_budget_turn(&scope, "d1", "t1", 500, "settled", 2_010)
                .unwrap()
        );

        // Now 400 more fits (500 + 400 = 900 <= 1000), and warned_80 does NOT re-fire!
        let r2 = reopened
            .reserve_budget_turn(&scope, "d2", "t1", Some(400), true, 2_020)
            .unwrap();
        assert!(!r2.newly_warned_80);

        // Cancel d2 releases its 400 reservation cleanly.
        assert!(
            reopened
                .settle_budget_turn(&scope, "d2", "t1", 0, "cancelled", 2_030)
                .unwrap()
        );
        let final_st = reopened.query_budget_status(&scope).unwrap();
        assert_eq!(final_st.settled_nano, "500");
        assert_eq!(final_st.reserved_nano, "0");
    }
}
