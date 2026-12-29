//! Review individual ledger facts even when equal and opposite corrections
//! leave the policy total unchanged. Only aggregates leave Core.
use super::{
    budget_store::{POLICY_KEY, add, invalid_ledger, parse_nano},
    contract::OrchestrationError,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Default)]
struct Totals {
    settled: u128,
    increase: u128,
    credit: u128,
    reserved: u128,
    unknown: u128,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PeriodAmounts {
    settled_nano: String,
    increase_nano: String,
    pub(super) credit_nano: String,
    reserved_nano: String,
    unknown_nano: String,
}

impl Totals {
    fn add_row(
        &mut self,
        state: &str,
        held: &str,
        actual: Option<&str>,
        baseline: &str,
    ) -> Result<()> {
        let baseline = parse_nano(baseline)?;
        let held = parse_nano(held)?;
        match (state, actual) {
            ("settled", Some(actual)) => {
                let amount = parse_nano(actual)?;
                self.settled = add(self.settled, amount)?;
                self.increase = add(self.increase, amount.saturating_sub(baseline))?;
                self.credit = add(self.credit, baseline.saturating_sub(amount))?;
            }
            ("released", Some("0")) => self.credit = add(self.credit, baseline)?,
            ("reserved", None) => self.reserved = add(self.reserved, held)?,
            ("unknown", None) => self.unknown = add(self.unknown, held)?,
            _ => return Err(invalid_ledger()),
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct ReviewedRows {
    pub digest: String,
    by_period: BTreeMap<i64, Totals>,
}

impl ReviewedRows {
    pub(super) fn before(&self, end: i64) -> Result<PeriodAmounts> {
        let mut sum = Totals::default();
        for period in self.by_period.range(..end).map(|(_, totals)| totals) {
            sum.settled = add(sum.settled, period.settled)?;
            sum.increase = add(sum.increase, period.increase)?;
            sum.credit = add(sum.credit, period.credit)?;
            sum.reserved = add(sum.reserved, period.reserved)?;
            sum.unknown = add(sum.unknown, period.unknown)?;
        }
        Ok(sum.project())
    }

    pub(super) fn amounts(&self, end: i64) -> PeriodAmounts {
        self.by_period
            .get(&end)
            .unwrap_or(&Totals::default())
            .project()
    }
}

impl Totals {
    fn project(&self) -> PeriodAmounts {
        let totals = self;
        PeriodAmounts {
            settled_nano: totals.settled.to_string(),
            increase_nano: totals.increase.to_string(),
            credit_nano: totals.credit.to_string(),
            reserved_nano: totals.reserved.to_string(),
            unknown_nano: totals.unknown.to_string(),
        }
    }
}

impl OrchestrationStore {
    /// Only status and explicit human renewal need the digest. Normal worker
    /// admission still uses the existing aggregate query and no event scan.
    pub(super) fn review_budget_rows(&self, scope: &str) -> Result<ReviewedRows> {
        let version: i32 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| store_err("read renewal schema version", e))?;
        let baseline = if version >= 14 {
            "b.accounted_nano,b.next_reset_at_ms"
        } else {
            "NULL,NULL"
        };
        let join = if version >= 14 {
            "LEFT JOIN budget_cycle_baselines b ON b.scope_key=r.scope_key
             AND b.dispatch_id=r.dispatch_id AND b.turn_id=r.turn_id"
        } else {
            ""
        };
        let revision = if version >= 19 {
            "(SELECT MAX(revision) FROM billing_turn_statements s
              WHERE s.dispatch_id=r.dispatch_id AND s.reservation_turn_id=r.turn_id)"
        } else {
            "NULL"
        };
        let sql = format!(
            "SELECT r.dispatch_id,r.turn_id,r.reset_at_ms,r.state,r.reserved_nano,r.settled_nano,
                {baseline},{revision} FROM budget_reservations r {join}
                WHERE r.scope_key=?1 AND r.dispatch_id!=?2 ORDER BY r.dispatch_id,r.turn_id"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| store_err("prepare budget renewal facts", e))?;
        let rows = stmt
            .query_map(params![scope, POLICY_KEY], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, Option<i64>>(8)?,
                ))
            })
            .map_err(|e| store_err("read budget renewal facts", e))?;
        let mut review = ReviewedRows::default();
        let mut digest = Sha256::new();
        digest.update(b"taomni.budget.rows.v1\0");
        for row in rows {
            let row = row.map_err(|e| store_err("decode budget renewal facts", e))?;
            let bytes = serde_json::to_vec(&row).map_err(|_| invalid_ledger())?;
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
            let (_, _, period, state, reserved, actual, baseline, next, _) = row;
            if let Some(amount) = baseline {
                let period = period.ok_or_else(invalid_ledger)?;
                if next.is_none_or(|t| t <= period) {
                    return Err(invalid_ledger());
                }
                review.by_period.entry(period).or_default().add_row(
                    &state,
                    &reserved,
                    actual.as_deref(),
                    &amount,
                )?;
            } else if next.is_some() {
                return Err(invalid_ledger());
            }
        }
        review.digest = hex::encode(digest.finalize());
        Ok(review)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{contract::AuthenticatedPrincipal, run_budget};
    use serde_json::json;

    #[test]
    fn r103_closed_period_delta_distinguishes_increases_credits_and_reopened_holds() {
        let mut s = OrchestrationStore::open_in_memory("adjustments").unwrap();
        let scope = "source:codex";
        let owner = AuthenticatedPrincipal::desktop_human("main", 100);
        s.set_budget_policy(scope, 100, Some(200), 100).unwrap();
        for (id, amount) in [("a", 20), ("b", 30), ("c", 10)] {
            s.reserve_budget_turn(scope, id, "t", Some(amount), true, 101)
                .unwrap();
            s.settle_budget_turn(scope, id, "t", amount, "settled", 102)
                .unwrap();
        }
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
            .unwrap();
        s.conn.execute_batch(
            "UPDATE budget_reservations SET settled_nano='30' WHERE dispatch_id='a';
             UPDATE budget_reservations SET settled_nano='20' WHERE dispatch_id='b';
             UPDATE budget_reservations SET state='unknown',settled_nano=NULL WHERE dispatch_id='c';"
        ).unwrap();
        let first = run_budget::status(&s, scope).unwrap();
        assert_eq!(first["totalCommittedNano"], "20");
        assert_eq!(first["previousPeriodUnresolved"], true);
        assert_eq!(first["closedPeriods"][0]["closingSettledNano"], "60");
        assert_eq!(
            first["periodAdjustments"]["200"],
            json!({
                "settledNano":"50","increaseNano":"10","creditNano":"10","reservedNano":"0","unknownNano":"10"
            })
        );
        assert!(
            s.renew_budget_policy(&owner, scope, 400, 600, 100, 401)
                .is_err()
        );
        s.settle_budget_turn(scope, "c", "t", 5, "settled", 402)
            .unwrap();
        let before = run_budget::status(&s, scope).unwrap();
        assert_eq!(before["totalCommittedNano"], "10");
        assert_eq!(before["historicalSettledNano"], "55");
        assert_eq!(before["periodAdjustments"]["200"]["creditNano"], "15");
        let repeated = run_budget::status(&s, scope).unwrap();
        assert_eq!(repeated["renewalReview"], before["renewalReview"]);
        s.renew_budget_policy(&owner, scope, 400, 600, 100, 403)
            .unwrap();
        let archived = run_budget::status(&s, scope).unwrap();
        assert_eq!(archived["totalCommittedNano"], "0");
        assert_eq!(archived["closedPeriods"][0]["closingLateCarryNano"], "10");
        assert_eq!(archived["closedPeriods"][1]["closingSettledNano"], "60");
        assert_eq!(
            archived["periodAdjustments"]["200"],
            json!({
                "settledNano":"55","increaseNano":"0","creditNano":"0","reservedNano":"0","unknownNano":"0"
            })
        );
    }
}
