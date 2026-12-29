//! Reconcile the visible page against every older period. A page cursor
//! belongs to one fully reviewed budget. No turn or account details cross it.
use super::{
    budget_adjustments::ReviewedRows,
    budget_store::{invalid_ledger, parse_nano},
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError},
    domain_auth, run_budget,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::Serialize;
use serde_json::{Value, json};
type Result<T> = std::result::Result<T, OrchestrationError>;
const PAGE: usize = 20;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClosedPeriod {
    pub(super) previous_reset_at_ms: i64,
    next_reset_at_ms: i64,
    previous_limit_nano: String,
    previous_warned_80: bool,
    closing_settled_nano: String,
    closing_late_carry_nano: String,
    closing_reserved_nano: String,
    closing_unknown_nano: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    closing_credit_nano: Option<String>,
    renewed_at_ms: i64,
}

fn changed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.budgetClosingChanged",
    )
}

impl OrchestrationStore {
    #[cfg(test)]
    pub(super) fn budget_cycle_history(&self, scope: &str) -> Result<Vec<ClosedPeriod>> {
        self.history_records(scope, None)
    }

    fn history_records(&self, scope: &str, before: Option<i64>) -> Result<Vec<ClosedPeriod>> {
        let version: i32 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| store_err("read budget history version", e))?;
        if version < 14 {
            return Ok(vec![]);
        }
        let credit = if version >= 27 {
            "closing_credit_nano"
        } else {
            "NULL"
        };
        let sql = format!(
            "SELECT previous_reset_at_ms,next_reset_at_ms,previous_limit_nano,previous_warned_80,
                closing_settled_nano,closing_late_carry_nano,renewed_at_ms,{credit}
             FROM budget_cycle_rollovers WHERE scope_key=?1
               AND (?2 IS NULL OR previous_reset_at_ms<?2)
             ORDER BY previous_reset_at_ms DESC LIMIT ?3"
        );
        let mut history = self
            .conn
            .prepare(&sql)
            .and_then(|mut stmt| {
                stmt.query_map(params![scope, before, PAGE as i64], |r| {
                    Ok(ClosedPeriod {
                        previous_reset_at_ms: r.get(0)?,
                        next_reset_at_ms: r.get(1)?,
                        previous_limit_nano: r.get(2)?,
                        previous_warned_80: r.get::<_, i64>(3)? != 0,
                        closing_settled_nano: r.get(4)?,
                        closing_late_carry_nano: r.get(5)?,
                        renewed_at_ms: r.get(6)?,
                        closing_credit_nano: r.get(7)?,
                        closing_reserved_nano: String::new(),
                        closing_unknown_nano: String::new(),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("read budget cycle history", e))?;
        for period in &mut history {
            if let Some(credit) = &period.closing_credit_nano {
                if parse_nano(credit)?.to_string() != *credit {
                    return Err(invalid_ledger());
                }
            }
            (period.closing_reserved_nano, period.closing_unknown_nano) =
                self.closing_holds(scope, period.next_reset_at_ms)?;
        }
        Ok(history)
    }

    pub(super) fn budget_history_page(
        &self,
        scope: &str,
        rows: &ReviewedRows,
        before: Option<i64>,
        result: &mut Value,
    ) -> Result<()> {
        let history = self.history_records(scope, before)?;
        // A boundary must match the end of the preceding complete page.
        if let Some(cursor) = before {
            if history.first().is_none_or(|p| p.next_reset_at_ms != cursor) {
                return Err(changed());
            }
            let skipped: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM budget_cycle_rollovers WHERE scope_key=?1 AND previous_reset_at_ms>=?2",
                params![scope,cursor],|row|row.get(0)
            ).map_err(|e|store_err("check budget page boundary",e))?;
            if skipped <= 0 || skipped % (PAGE as i64) != 0 {
                return Err(changed());
            }
        }
        let oldest = history.last().map(|p| p.previous_reset_at_ms).unwrap_or(0);
        let count: i64 = if history.len() == PAGE {
            self.conn.query_row(
                "SELECT COUNT(*) FROM budget_cycle_rollovers WHERE scope_key=?1 AND previous_reset_at_ms<?2",
                params![scope,oldest],|row|row.get(0)
            ).map_err(|e|store_err("count earlier budget periods",e))?
        } else {
            0
        };
        let adjustments = history
            .iter()
            .map(|period| {
                let end = period.previous_reset_at_ms;
                (end.to_string(), json!(rows.amounts(end)))
            })
            .collect::<serde_json::Map<_, _>>();
        result["closedPeriods"] = json!(history);
        result["periodAdjustments"] = Value::Object(adjustments);
        result["historyRemainder"] = json!({"periodCount":count,"amounts":rows.before(oldest)?});
        Ok(())
    }

    pub(super) fn earlier_budget_history(
        &self,
        actor: &AuthenticatedPrincipal,
        scope: &str,
        p: &Value,
        locked: bool,
    ) -> Result<Value> {
        if locked {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                false,
                "orch.error.vaultLocked",
            ));
        }
        if !domain_auth::is_desktop_human(actor)
            || actor.channel != "desktop:main"
            || actor.audience != "taomni.orchestration.desktop"
        {
            return Err(OrchestrationError::new(
                ErrorCode::HumanRequired,
                false,
                "orch.error.humanRequired",
            ));
        }
        if p.as_object().is_none_or(|obj| obj.len() != 3) || p["scopeKey"].as_str() != Some(scope) {
            return Err(changed());
        }
        let cursor = p["historyBeforeMs"]
            .as_i64()
            .filter(|v| (1..=8_640_000_000_000_000).contains(v))
            .ok_or_else(changed)?;
        let review = p["historyReview"]
            .as_str()
            .filter(|r| r.len() == 64)
            .ok_or_else(changed)?;
        let budget = self.query_budget_status(scope)?;
        let rows = self.review_budget_rows(scope)?;
        if review != run_budget::review_digest(self, &budget, &rows) {
            return Err(changed());
        }
        let mut result = json!({"scopeKey":scope,"historyBeforeMs":cursor,"historyReview":review});
        self.budget_history_page(scope, &rows, Some(cursor), &mut result)?;
        Ok(result)
    }
}

#[cfg(test)]
#[path = "budget_history_tests.rs"]
mod tests;
