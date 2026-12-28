//! Durable financing contracts for unattended occurrences. The fired template
//! and current policy are independent inputs; neither caller task parameters
//! nor a later template replacement can weaken an existing obligation.
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

pub(super) fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.delegateBudgetScopeDenied",
    )
}

fn estimate(value: &Value) -> Option<u128> {
    value
        .as_str()
        .and_then(|n| n.parse().ok())
        .or_else(|| value.as_u64().map(u128::from))
        .filter(|n| *n > 0 && *n <= 999_999_999_999_999_999)
}

fn bounds(spec: &Value) -> Result<(u128, bool), OrchestrationError> {
    let cap = estimate(&spec["estimatedTurnNano"]).ok_or_else(denied)?;
    let strict = match spec["turnMode"].as_str() {
        Some("strict") => true,
        Some("reserve") => false,
        _ => return Err(denied()),
    };
    Ok((cap, strict))
}

/// A legacy Run-sponsored trigger must retain the real Run's bound funding,
/// including later narrowing of any root turn contract. The independent
/// trigger policy deliberately does not depend on an active original Run.
fn check_origin(
    store: &OrchestrationStore,
    scope: &str,
    owner: &str,
    project: &str,
    agent: &str,
    cap: u128,
    strict: bool,
) -> Result<(), OrchestrationError> {
    let Some(origin) = scope.strip_prefix("run:") else {
        return Ok(());
    };
    let valid: bool = store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND coordinator_principal=?2 AND project_id=?3 AND lead_agent=?4 AND state IN ('active','settled'))",
        params![origin,owner,project,agent],|r|r.get(0),
    ).map_err(|e|store_err("resolve automation origin",e))?;
    if !valid {
        return Err(denied());
    }
    let roots: Vec<String> = store
        .conn
        .prepare("SELECT spec_json FROM tasks WHERE run_id=?1 AND parent_task_id IS NULL")
        .and_then(|mut stmt| {
            stmt.query_map([origin], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()
        })
        .map_err(|e| store_err("read automation origin terms", e))?;
    for raw in roots {
        let spec: Value = serde_json::from_str(&raw).map_err(|_| denied())?;
        if let Some(mode) = spec.get("turnMode").filter(|v| !v.is_null()) {
            match mode.as_str() {
                Some("strict") if !strict => return Err(denied()),
                Some("strict" | "reserve") => {}
                _ => return Err(denied()),
            }
        }
        if let Some(n) = spec
            .get("estimatedTurnNano")
            .or_else(|| spec.get("estimatedCostNano"))
            .filter(|v| !v.is_null())
        {
            if cap > estimate(n).ok_or_else(denied)? {
                return Err(denied());
            }
        }
    }
    Ok(())
}

pub(super) struct Binding {
    pub trigger: String,
    pub scope: String,
    estimate: Option<String>,
    mode: Option<String>,
}

pub(super) fn load_binding(
    store: &OrchestrationStore,
    run: &str,
) -> Result<Option<Binding>, OrchestrationError> {
    store.conn.query_row("SELECT trigger_id,scope_key,estimated_nano,turn_mode FROM automation_run_budgets WHERE run_id=?1", [run], |r| Ok(Binding{trigger:r.get(0)?,scope:r.get(1)?,estimate:r.get(2)?,mode:r.get(3)?}))
        .optional().map_err(|e|store_err("read occurrence financing",e))
}

pub(super) fn record_binding(
    store: &OrchestrationStore,
    run: &str,
    trigger: &str,
    config: &Value,
) -> Result<(), OrchestrationError> {
    let own = format!("trigger:{trigger}");
    let scope = config["budgetScopeKey"].as_str().unwrap_or(&own);
    store.conn.execute("INSERT INTO automation_run_budgets(run_id,trigger_id,scope_key,estimated_nano,turn_mode) VALUES(?1,?2,?3,?4,?5)",params![run,trigger,scope,config["estimatedTurnNano"].as_str(),config["turnMode"].as_str()])
        .map_err(|e|store_err("record occurrence financing",e))?;
    if let Some(key) = config["billingProof"].as_str() {
        store
            .conn
            .execute(
                "INSERT INTO automation_billing_pins(run_id,proof_key)VALUES(?1,?2)",
                params![run, key],
            )
            .map_err(|e| store_err("record occurrence billing pin", e))?;
    }
    Ok(())
}

pub(super) fn template_valid(
    store: &OrchestrationStore,
    trigger: &str,
    owner: &str,
    project: &str,
    config: &Value,
) -> Result<(), OrchestrationError> {
    let own = format!("trigger:{trigger}");
    let scope = config["budgetScopeKey"].as_str().unwrap_or(&own);
    if scope != own && !scope.starts_with("run:") {
        return Err(denied());
    }
    let (cap, strict) = bounds(config)?;
    let agent = config["leadAgent"].as_str().ok_or_else(denied)?;
    if strict && !super::run_budget::supports_cap(agent) {
        return Err(denied());
    }
    check_origin(store, scope, owner, project, agent, cap, strict)
}

/// Claim/resume runs inside the dispatch transaction. Resolve the immutable
/// occurrence identity, current template and actual Run/source, not a
/// user-controlled triggerId or accountScope in the task spec.
pub(super) fn validate_claim(
    store: &OrchestrationStore,
    run: &str,
    spec: &Value,
    execution_agent: Option<&str>,
) -> Result<Option<Binding>, OrchestrationError> {
    let Some(binding) = load_binding(store, run)? else {
        // Legacy malformed trigger tasks cannot execute without binding.
        if matches!(spec["kind"].as_str(), Some("cron" | "webhook")) {
            return Err(denied());
        }
        return Ok(None);
    };
    let (owner,project,lead,enabled,raw): (String,String,String,bool,String) = store.conn.query_row(
        "SELECT r.coordinator_principal,r.project_id,r.lead_agent,a.enabled,a.config_json
         FROM runs r JOIN automation_triggers a ON a.id=?2 AND a.owner=r.coordinator_principal AND a.project_id=r.project_id WHERE r.id=?1",
        params![run,binding.trigger],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
    ).optional().map_err(|e|store_err("resolve live automation policy",e))?.ok_or_else(denied)?;
    let config: Value = serde_json::from_str(&raw).map_err(|_| denied())?;
    let own = format!("trigger:{}", binding.trigger);
    let current_scope = config["budgetScopeKey"].as_str().unwrap_or(&own);
    if !enabled
        || current_scope != binding.scope
        || config["leadAgent"].as_str() != Some(&lead)
        || (matches!(spec["kind"].as_str(), Some("cron" | "webhook"))
            && execution_agent.is_some_and(|agent| agent != lead))
        || !super::automation_rt::explicit_credentials_proven(&config)
    {
        return Err(denied());
    }
    let (cap, strict) = bounds(spec)?;
    let (live_cap, live_strict) = bounds(&config)?;
    let initial_cap = binding
        .estimate
        .as_deref()
        .and_then(|v| estimate(&Value::String(v.into())))
        .ok_or_else(denied)?;
    let initial_strict = match binding.mode.as_deref() {
        Some("strict") => true,
        Some("reserve") => false,
        _ => return Err(denied()),
    };
    if cap > initial_cap || cap > live_cap || (initial_strict || live_strict) && !strict {
        return Err(denied());
    }
    check_origin(store, &binding.scope, &owner, &project, &lead, cap, strict)?;
    // The owner's explicit mandatory scope must still exist. A trigger's
    // aggregate policy cannot be replaced by an empty set of matched scopes.
    store.query_budget_status(&binding.scope).map_err(|err| {
        if err.code == ErrorCode::NotFound {
            denied()
        } else {
            err
        }
    })?;
    Ok(Some(binding))
}

pub(super) fn wake_trigger_tasks(
    store: &OrchestrationStore,
    trigger: &str,
) -> Result<(), OrchestrationError> {
    store.conn.execute("DELETE FROM budget_blocks WHERE run_id IN (SELECT run_id FROM automation_run_budgets WHERE trigger_id=?1)
        OR scope_key IN (SELECT scope_key FROM automation_run_budgets WHERE trigger_id=?1)", [trigger])
        .map_err(|e|store_err("wake changed automation policy",e))?;
    Ok(())
}
