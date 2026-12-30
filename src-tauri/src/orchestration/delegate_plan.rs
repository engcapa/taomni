//! Explicit, reviewable read-only coordinator plans. Delegating creates
//! another budget hold. A local reserve is never a remote price guarantee.
use super::{
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError},
    delegate_authority::{AUDIENCE, supports_agent},
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "delegate_subplan.rs"]
pub(super) mod subplan;

type Result<T> = std::result::Result<T, OrchestrationError>;
pub(super) const SCOPE: &str = "delegate.task";
pub(super) const STATUS: &str = "delegate.status";

pub(super) fn status_scope(scope: &[String]) -> bool {
    scope.len() == 3
        && [SCOPE, STATUS, "worktree:read"]
            .iter()
            .all(|key| scope.iter().any(|s| s == key))
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.delegatePlanChanged",
    )
}

pub(super) fn selected(agent: &str, optional: &[String]) -> Result<bool> {
    if !optional.iter().any(|s| s == SCOPE || s == STATUS) {
        return Ok(false);
    }
    let selected =
        optional == [SCOPE] || optional == [SCOPE, STATUS] || optional == [STATUS, SCOPE];
    if !cfg!(target_os = "linux") || !selected || !supports_agent(agent) {
        return Err(stale());
    }
    Ok(true)
}

fn exact(scope: &[String], status: bool) -> bool {
    if status {
        return status_scope(scope);
    }
    scope.len() == 2
        && scope.iter().any(|s| s == "worktree:read")
        && scope.iter().any(|s| s == SCOPE)
}

fn amount(raw: &str) -> Result<u128> {
    raw.parse::<u128>()
        .ok()
        .filter(|n| *n > 0 && raw.len() <= 18 && n.to_string() == raw)
        .ok_or_else(stale)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Budget {
    limit_nano: String,
    turn_nano: String,
    // Omission must preserve the approved v1 digest of existing plans.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    child_status: bool,
}

impl Budget {
    fn validated(raw: Value) -> Result<Self> {
        if raw.get("childStatus").is_some_and(|value| value != true) {
            return Err(stale());
        }
        let b: Self = serde_json::from_value(raw).map_err(|_| stale())?;
        if amount(&b.limit_nano)? < 2 * amount(&b.turn_nano)? {
            return Err(stale());
        }
        Ok(b)
    }

    pub(super) fn extract(
        raw: &mut Value,
        principal: &AuthenticatedPrincipal,
        continuation: bool,
    ) -> Result<Option<Self>> {
        let data = raw.as_object_mut().ok_or_else(stale)?;
        let budget = data.remove("delegateBudget");
        let scope = data.get("requestedScope").and_then(Value::as_array);
        if !scope.is_some_and(|list| list.iter().any(|s| s == SCOPE || s == STATUS))
            && budget.is_none()
        {
            return Ok(None);
        }
        if !cfg!(target_os = "linux")
            || continuation
            || !super::domain_auth::is_desktop_human(principal)
            || principal.channel != "desktop:main"
            || principal.audience != "taomni.orchestration.desktop"
            || !data
                .get("leadAgent")
                .and_then(Value::as_str)
                .is_some_and(supports_agent)
            || (data.get("leadAgent") == Some(&json!("acp-v2")) && !data.contains_key("acpPeerRef"))
        {
            return Err(stale());
        }
        let budget = Self::validated(budget.ok_or_else(stale)?)?;
        let requested = scope
            .ok_or_else(stale)?
            .iter()
            .map(|s| s.as_str().map(str::to_owned).ok_or_else(stale))
            .collect::<Result<Vec<_>>>()?;
        if !exact(&requested, budget.child_status) {
            return Err(stale());
        }
        Ok(Some(budget))
    }

    pub(super) fn stage(
        self,
        s: &mut OrchestrationStore,
        run: &str,
        task: &str,
        now: i64,
    ) -> Result<()> {
        let key = format!("run:{run}");
        let limit = amount(&self.limit_nano)?;
        s.set_budget_policy(&key, limit, None, now)?;
        super::run_budget::configure(
            s,
            &key,
            limit,
            &json!({"turnNano":self.turn_nano,"turnMode":"reserve"}),
        )?;
        let changed = s
            .conn
            .execute(
                "UPDATE tasks SET role='coordinator',spec_json=json_set(spec_json,
                '$.role','coordinator','$.delegateBudget',json(?3))
             WHERE id=?1 AND run_id=?2 AND parent_task_id IS NULL AND active_dispatch_id IS NULL
              AND json_extract(spec_json,'$.planOnly')=1 AND role='worker'
              AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=?2 AND t.id<>?1)",
                params![task, run, json!(self).to_string()],
            )
            .map_err(|e| store_err("prepare dedicated delegation", e))?;
        if changed != 1 {
            return Err(stale());
        }
        review(s, task, true).map(|_| ())
    }
}

struct Review {
    budget: Budget,
    digest: String,
}

fn review(s: &OrchestrationStore, task: &str, planned: bool) -> Result<Review> {
    let (run,agent,obj,project,base,scope,spec):(String,String,String,String,String,String,String)=s.conn.query_row(
        "SELECT r.id,r.lead_agent,r.objective,r.project_id,r.base_ref,t.requested_scope_json,t.spec_json
         FROM tasks t JOIN runs r ON t.run_id=r.id AND t.agent_id=r.lead_agent
         WHERE t.id=?1 AND t.parent_task_id IS NULL AND t.role='coordinator'
           AND r.state='active' AND json_extract(t.spec_json,'$.planOnly')=?2",
        params![task,planned],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))
    ).map_err(|_|stale())?;
    let spec: Value = serde_json::from_str(&spec).map_err(|_| stale())?;
    let scope: Vec<String> = serde_json::from_str(&scope).map_err(|_| stale())?;
    let budget = Budget::validated(spec["delegateBudget"].clone())?;
    let policy = s.query_budget_status(&format!("run:{run}"))?;
    if !exact(&scope, budget.child_status)
        || !supports_agent(&agent)
        || spec["role"] != "coordinator"
        || spec["phase"] != "analyze"
        || spec["objective"] != obj
        || spec["projectId"] != project
        || spec["baseRef"] != base
        || spec["strictBudget"] != true
        || spec["turnMode"] != "reserve"
        || spec["estimatedTurnNano"] != budget.turn_nano
        || spec.get("accountScope").is_some()
        || spec.get("budgetScopeKey").is_some()
        || spec.get("modelId").is_some()
        || policy.limit_nano != budget.limit_nano
        || policy.reset_at_ms.is_some()
        || policy.previous_period_unresolved
        || (planned && policy.total_committed_nano != "0")
    {
        return Err(stale());
    }
    let digest = hex::encode(Sha256::digest(
        json!([
            "taomni.delegate.plan.v1",
            s.generation(),
            task,
            run,
            agent,
            project,
            base,
            obj,
            spec["pinnedBaseCommit"],
            spec["acpPeerRef"],
            budget
        ])
        .to_string(),
    ));
    Ok(Review { budget, digest })
}

pub(super) fn project(s: &OrchestrationStore, tasks: &mut Value) {
    let Some(rows) = tasks.as_array_mut() else {
        return;
    };
    for task in rows {
        if cfg!(target_os = "linux")
            && task["state"] == "running"
            && task["dispatchState"] == "active"
            && task["slotHeld"] == true
            && task["requestedScope"]
                .as_array()
                .is_some_and(|v| v.iter().any(|s| s == STATUS))
            && let Some(id) = task["id"].as_str()
            && let Ok((slot, view, alternate)) = subplan::preview(s, id, super::store::now_ms())
        {
            task[slot] = view;
            if let Some(alternate) = alternate {
                task["alternateCoordinator"] = alternate;
            }
        }
        if task["planOnly"] == true
            && task["requestedScope"]
                .as_array()
                .is_some_and(|v| v.iter().any(|s| s == SCOPE))
            && let Some(id) = task["id"].as_str()
            && let Ok(preview) = review(s, id, true)
        {
            task["delegatePlan"] = json!({"review":preview.digest,"budget":preview.budget});
        }
    }
}

pub(super) fn approve(
    s: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    run: &str,
    scope: Option<&[String]>,
    receipt: Option<&Value>,
    now: i64,
) -> Result<()> {
    let pending:Option<String>=s.conn.query_row(
        "SELECT id FROM tasks WHERE run_id=?1 AND json_extract(spec_json,'$.planOnly')=1
          AND (json_type(spec_json,'$.delegateBudget') IS NOT NULL OR
            EXISTS(SELECT 1 FROM json_each(requested_scope_json) WHERE value IN ('delegate.task','delegate.status'))) LIMIT 1",
        [run],|r|r.get(0)
    ).optional().map_err(|_|stale())?;
    let Some(task) = pending else {
        if receipt.is_some() || scope.is_some_and(|v| v.iter().any(|s| s == SCOPE || s == STATUS)) {
            return Err(stale());
        }
        return Ok(());
    };
    if !cfg!(target_os = "linux")
        || principal.channel != "desktop:main"
        || principal.audience != "taomni.orchestration.desktop"
        || !super::domain_auth::is_desktop_human(principal)
    {
        return Err(stale());
    }
    let preview = review(s, &task, true)?;
    if !scope.is_some_and(|scope| exact(scope, preview.budget.child_status))
        || receipt.and_then(Value::as_str) != Some(preview.digest.as_str())
    {
        return Err(stale());
    }
    let changed = s
        .conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at)
         SELECT 'delegate.plan.v1.'||?1,?2,?3
         WHERE NOT EXISTS(SELECT 1 FROM tasks WHERE run_id=?4 AND id<>?1)",
            params![task, json!(preview.digest).to_string(), now, run],
        )
        .map_err(|_| stale())?;
    if changed != 1 {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn restricted(s: &OrchestrationStore, task: &str) -> Result<bool> {
    s.conn
        .query_row(
            "SELECT json_type(spec_json,'$.delegateBudget') IS NOT NULL
            OR (role='coordinator' AND parent_task_id IS NOT NULL)
            OR json_type(spec_json,'$.subCoordinator') IS NOT NULL
            OR (json_type(spec_json,'$.approvedAtMs') IS NOT NULL AND
              EXISTS(SELECT 1 FROM json_each(requested_scope_json) WHERE value IN ('delegate.task','delegate.status')))
         FROM tasks WHERE id=?1",
            [task],
            |r| r.get(0),
        )
        .map_err(|_| stale())
}

pub(super) fn check(s: &OrchestrationStore, task: &str, managed: bool) -> Result<()> {
    if !restricted(s, task)? {
        return Ok(());
    }
    if !managed {
        return Err(stale());
    }
    if subplan::nested(s, task)? {
        return subplan::verify(s, task, super::store::now_ms());
    }
    let current = review(s, task, false)?;
    let ok:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key='delegate.plan.v1.'||?1 AND value_json=?2)",
        params![task,json!(current.digest).to_string()],|r|r.get(0)
    ).map_err(|_|stale())?;
    if !ok {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn check_status(store: &OrchestrationStore, task: &str) -> Result<()> {
    let current = review(store, task, false)?;
    if !current.budget.child_status || !restricted(store, task)? {
        return Err(stale());
    }
    check(store, task, true)
}

pub(super) fn authorize_coordinator(
    store: &OrchestrationStore,
    task: &str,
    actor: &AuthenticatedPrincipal,
    cmd: &str,
) -> Result<()> {
    if !restricted(store, task)? {
        return Ok(());
    }
    match (actor.audience.as_str(), cmd) {
        (AUDIENCE, "domain.execute") => check(store, task, true),
        ("cli", "worker.done" | "task.progress" | "question.ask") => Ok(()),
        _ => Err(stale()),
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "delegate_plan_tests.rs"]
mod tests;
