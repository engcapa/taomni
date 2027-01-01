//! Explicit, blocking rollover of unresolved turn reservations. Amounts are
//! never moved or rewritten. A zero accounted baseline for a newly carried
//! turn charges its entire eventual settlement to the successor period.
use super::{
    budget_actor_recovery::FENCED_EXIT,
    budget_store::{BudgetScopeStatus, add, invalid_ledger, parse_nano},
    contract::OrchestrationError,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

type Result<T> = std::result::Result<T, OrchestrationError>;
const MAX_HOLDS: usize = 512;

#[derive(Serialize)]
struct Hold {
    dispatch: String,
    turn: String,
    state: String,
    nano: String,
    updated: i64,
    epoch: i64,
    phase: String,
    submission: String,
    slot: bool,
    exit: bool,
    settled_at: Option<i64>,
}

pub(super) struct Plan {
    pub review: String,
    holds: Vec<Hold>,
}

impl Plan {
    pub(super) fn record(&self, store: &OrchestrationStore, scope: &str, next: i64) -> Result<()> {
        for h in &self.holds {
            store
                .conn
                .execute(
                    "INSERT INTO budget_cycle_holds(scope_key,next_reset_at_ms,dispatch_id,turn_id,
                  dispatch_epoch,closing_state,closing_nano) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![scope, next, h.dispatch, h.turn, h.epoch, h.state, h.nano],
                )
                .map_err(|e| store_err("archive carried turn", e))?;
        }
        Ok(())
    }
}

impl OrchestrationStore {
    fn holds_available(&self) -> Result<bool> {
        self.conn
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))
            .map(|v| v >= 22)
            .map_err(|e| store_err("read hold schema", e))
    }

    pub(super) fn carry_plan(&self, budget: &BudgetScopeStatus) -> Result<Option<Plan>> {
        let Some(reset) = budget.reset_at_ms else {
            return Ok(None);
        };
        if budget.previous_period_unresolved
            || (budget.reserved_nano == "0" && budget.unknown_nano == "0")
            || !self.holds_available()?
        {
            return Ok(None);
        }
        let scope = &budget.scope_key;
        let mut q = self
            .conn
            .prepare(&format!(
                "SELECT b.dispatch_id,b.turn_id,b.state,b.reserved_nano,b.updated_at_ms,
                d.epoch,d.state,d.submission,d.slot_held,f.dispatch_id IS NOT NULL,d.settled_at
             FROM budget_reservations b JOIN dispatches d ON d.id=b.dispatch_id
             LEFT JOIN fenced_dispatch_exits f ON {FENCED_EXIT}
             WHERE b.scope_key=?1 AND b.state IN ('reserved','unknown')
               AND b.reset_at_ms=?2 AND b.settled_nano IS NULL
             ORDER BY b.dispatch_id,b.turn_id LIMIT ?3"
            ))
            .map_err(|e| store_err("prepare unresolved turns", e))?;
        let rows = q
            .query_map(params![scope, reset, MAX_HOLDS as i64 + 1], |r| {
                Ok(Hold {
                    dispatch: r.get(0)?,
                    turn: r.get(1)?,
                    state: r.get(2)?,
                    nano: r.get(3)?,
                    updated: r.get(4)?,
                    epoch: r.get(5)?,
                    phase: r.get(6)?,
                    submission: r.get(7)?,
                    slot: r.get(8)?,
                    exit: r.get(9)?,
                    settled_at: r.get(10)?,
                })
            })
            .map_err(|e| store_err("read unresolved turns", e))?;
        let mut holds = Vec::new();
        let mut current = HashSet::new();
        let (mut reserved, mut unknown) = (0, 0);
        for row in rows {
            let h = row.map_err(|e| store_err("decode unresolved turn", e))?;
            let amount = parse_nano(&h.nano)?;
            if amount == 0
                || holds.len() == MAX_HOLDS
                || h.epoch < 1
                || !matches!(
                    h.phase.as_str(),
                    "starting" | "active" | "stopping" | "fenced" | "settled"
                )
            {
                return Ok(None);
            }
            if h.state == "reserved" {
                reserved = add(reserved, amount)?;
            } else {
                unknown = add(unknown, amount)?;
            }
            if (h.epoch == 1 && h.turn == "turn-1")
                || (h.epoch > 1 && h.turn == format!("resume-{}", h.epoch))
            {
                current.insert(h.dispatch.clone());
            }
            holds.push(h);
        }
        // The join must not silently drop orphaned, legacy or unperioded holds.
        if holds.is_empty()
            || reserved.to_string() != budget.reserved_nano
            || unknown.to_string() != budget.unknown_nano
            || self.actor_outside_budget_holds(scope, &current)?
        {
            return Ok(None);
        }
        let mut digest = Sha256::new();
        digest.update(b"taomni.budget.hold.v1\0");
        digest.update(super::run_budget::renewal_review(self, budget)?);
        digest.update(serde_json::to_vec(&holds).map_err(|_| invalid_ledger())?);
        Ok(Some(Plan {
            review: hex::encode(digest.finalize()),
            holds,
        }))
    }

    /// Existing admission also checks previous_period_unresolved. A signed
    /// amount or a zero release alone does not prove that the process exited.
    pub(super) fn carried_actor_pending(&self, scope: &str, next: Option<i64>) -> Result<bool> {
        if next.is_none() || !self.holds_available()? {
            return Ok(false);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM budget_cycle_holds h
             LEFT JOIN dispatches d ON d.id=h.dispatch_id
             LEFT JOIN fenced_dispatch_exits f ON {FENCED_EXIT}
             WHERE h.scope_key=?1 AND h.next_reset_at_ms=?2
               AND (d.id IS NULL OR d.epoch!=h.dispatch_epoch OR d.slot_held!=0 OR NOT (
                  (d.state='settled' AND d.settled_at IS NOT NULL)
                  OR (d.state='fenced' AND f.dispatch_id IS NOT NULL))))"
                ),
                params![scope, next],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check carried actor exit", e))
    }

    pub(super) fn closing_holds(&self, scope: &str, next: i64) -> Result<(String, String)> {
        let (mut reserved, mut unknown) = (0, 0);
        if self.holds_available()? {
            let mut q = self
                .conn
                .prepare(
                    "SELECT closing_state,closing_nano FROM budget_cycle_holds
                 WHERE scope_key=?1 AND next_reset_at_ms=?2",
                )
                .map_err(|e| store_err("prepare carry history", e))?;
            let rows = q
                .query_map(params![scope, next], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(|e| store_err("read carry history", e))?;
            for row in rows {
                let (state, nano) = row.map_err(|e| store_err("decode carry history", e))?;
                match state.as_str() {
                    "reserved" => reserved = add(reserved, parse_nano(&nano)?)?,
                    "unknown" => unknown = add(unknown, parse_nano(&nano)?)?,
                    _ => return Err(invalid_ledger()),
                }
            }
        }
        Ok((reserved.to_string(), unknown.to_string()))
    }
}

#[cfg(test)]
#[path = "budget_carry_tests.rs"]
mod tests;
