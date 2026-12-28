//! Explicit per-turn ceilings for supervised plans. A reservation is not a provider limit.
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::supervisor_actors::{ResolvedAdapter, resolve_provider_model};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidBudget")
}
pub(super) fn configure(
    store: &mut OrchestrationStore,
    scope: &str,
    total: u128,
    p: &Value,
) -> Result<(), OrchestrationError> {
    if p.get("turnNano").is_none() && p.get("turnMode").is_none() {
        return Ok(());
    }
    let run = scope.strip_prefix("run:").ok_or_else(invalid)?;
    let amount = p["turnNano"]
        .as_str()
        .and_then(|s| s.parse::<u128>().ok())
        .filter(|n| *n > 0 && *n <= total && *n <= 999_999_999_999_999_999)
        .ok_or_else(invalid)?;
    let mode = p["turnMode"]
        .as_str()
        .filter(|m| matches!(*m, "strict" | "reserve"))
        .ok_or_else(invalid)?;
    // Permit explicit narrowing, not a replacement with a weaker contract.
    super::automation_budget::validate_claim(
        store,
        run,
        &json!({"estimatedTurnNano": amount.to_string(), "turnMode": mode}),
        None,
    )?;
    // Reconfigure only tasks that have no live actor. Existing reservations stay intact.
    let updated = store
        .conn
        .execute(
            "UPDATE tasks SET spec_json=json_set(spec_json,
        '$.estimatedTurnNano',?2,'$.turnMode',?3,'$.strictBudget',json('true'))
        WHERE run_id=?1 AND active_dispatch_id IS NULL AND parent_task_id IS NULL
        AND state NOT IN ('completed','cancelled','failed')
        AND json_extract(spec_json,'$.raceId') IS NULL",
            params![run, amount.to_string(), mode],
        )
        .map_err(|e| store_err("configure turn budget", e))?;
    if updated == 0 {
        return Err(invalid());
    }
    // An estimate change may unblock a task waiting on an account/source/env
    // ceiling rather than on this Run key. Re-evaluate all affected candidates.
    store
        .conn
        .execute("DELETE FROM budget_blocks WHERE run_id=?1", [run])
        .map_err(|e| store_err("wake reconfigured run budgets", e))?;
    Ok(())
}

/// A freshness check for the displayed closing amounts, never an authorization.
/// Do not include presentation fields such as a floating-point utilization or
/// a transient scheduler block. Only the writer decides whether renewal is safe.
pub(super) fn renewal_review(
    store: &OrchestrationStore,
    budget: &super::budget_store::BudgetScopeStatus,
) -> Result<String, OrchestrationError> {
    let rows = store.review_budget_rows(&budget.scope_key)?;
    Ok(review_digest(store, budget, &rows))
}

fn review_digest(
    store: &OrchestrationStore,
    budget: &super::budget_store::BudgetScopeStatus,
    rows: &super::budget_adjustments::ReviewedRows,
) -> String {
    use sha2::{Digest, Sha256};
    let snapshot = json!([
        "taomni.budget.close.v2",
        rows.digest,
        store.generation(),
        budget.scope_key,
        budget.reset_at_ms,
        budget.limit_nano,
        budget.settled_nano,
        budget.reserved_nano,
        budget.unknown_nano,
        budget.historical_settled_nano,
        budget.late_settled_carry_nano,
        budget.previous_period_unresolved,
        budget.warned_80,
    ]);
    hex::encode(Sha256::digest(snapshot.to_string().as_bytes()))
}

pub(super) fn status(store: &OrchestrationStore, scope: &str) -> Result<Value, OrchestrationError> {
    let budget = store.query_budget_status(scope)?;
    let previous_unresolved = budget.previous_period_unresolved;
    let expired = budget
        .reset_at_ms
        .is_some_and(|deadline| deadline <= super::store::now_ms());
    let actor_recovery = expired && store.budget_cycle_actor_recovery_required(scope)?;
    let mut result = json!(budget);
    let rows = store.review_budget_rows(scope)?;
    result["renewalReview"] = json!(review_digest(store, &budget, &rows));
    result["actorRecoveryRequired"] = json!(actor_recovery);
    if expired {
        if let Some(plan) = store.carry_plan(&budget)? {
            result["carryReview"] = json!(plan.review);
        }
    }
    let history = store.budget_cycle_history(scope)?;
    let adjustments = history
        .iter()
        .map(|period| {
            let end = period.previous_reset_at_ms;
            (end.to_string(), json!(rows.amounts(end)))
        })
        .collect::<serde_json::Map<_, _>>();
    result["closedPeriods"] = json!(history);
    result["periodAdjustments"] = Value::Object(adjustments);
    let blocked: Option<String> = store
        .conn
        .query_row(
            "SELECT reason FROM budget_blocks WHERE scope_key=?1
        ORDER BY blocked_at_ms DESC LIMIT 1",
            [scope],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| store_err("budget block reason", e))?;
    if actor_recovery {
        result["blocked"] = json!(true);
        result["blockReason"] = json!("orch.error.budgetActorRecoveryRequired");
    } else if previous_unresolved {
        result["blocked"] = json!(true);
        result["blockReason"] = json!("orch.error.budgetPreviousPeriodUnresolved");
    } else if expired {
        result["blocked"] = json!(true);
        result["blockReason"] = json!("orch.error.budgetResetRequired");
    } else if let Some(reason) = blocked {
        result["blocked"] = json!(true);
        result["blockReason"] = json!(reason);
    }
    Ok(result)
}

pub(super) fn supports_cap(agent: &str) -> bool {
    resolve_provider_model(agent, None)
        .is_ok_and(|m| matches!(m.adapter, ResolvedAdapter::ClaudeCode))
}

pub(super) fn launch_limit(spec: &Value) -> Option<String> {
    if spec["turnMode"] != "strict" {
        return None;
    }
    let nano = spec["estimatedTurnNano"]
        .as_str()?
        .parse::<u128>()
        .ok()
        .filter(|n| *n > 0 && *n <= 999_999_999_999_999_999)?;
    Some(format!(
        "{}.{:09}",
        nano / 1_000_000_000,
        nano % 1_000_000_000
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_turn_limit_is_not_a_float_or_an_estimate() {
        assert_eq!(
            launch_limit(&json!({"turnMode":"strict","estimatedTurnNano":"1000000001"})).as_deref(),
            Some("1.000000001")
        );
        assert_eq!(
            launch_limit(&json!({"turnMode":"reserve","estimatedTurnNano":"1000000001"})),
            None
        );
        assert!(!supports_cap("Codex"));
        assert!(supports_cap("Claude Code"));
    }
}
