//! Internal MCP `delegate_task` handler reusing P0 parent-child task semantics, scope attenuation,
//! depth limit, persistent budget reservation, and cancel cascade (T2 / AC-02, AC-06 / TASK-21c).
//!
//! Strictly internal — external MCP clients remain P3 and are unconditionally denied here!

use super::contract::{
    AuthenticatedPrincipal, CreateTaskParams, ErrorCode, OrchestrationError, PrincipalRole,
};
use super::policy::GrantScope;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateTaskInput {
    pub run_id: String,
    pub parent_task_id: String,
    pub title: String,
    pub agent_id: String,
    pub requested_scope: Vec<String>,
    pub spec: Value,
    pub budget_scope_key: Option<String>,
    pub estimated_nano: Option<u128>,
    pub strict_budget: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateTaskReceipt {
    pub task_id: String,
    pub state: String,
    pub effective_actions: Vec<String>,
    pub seq: u64,
}

/// Internal MCP `delegate_task` tool entrypoint (TASK-21c).
pub fn handle_internal_delegate_task(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    parent_grant: &GrantScope,
    child_requested_grant: &GrantScope,
    input: &DelegateTaskInput,
    now: i64,
) -> Result<DelegateTaskReceipt, OrchestrationError> {
    if !matches!(
        principal.role,
        PrincipalRole::Coordinator | PrincipalRole::Human
    ) {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.delegateTaskRoleDenied",
        ));
    }
    if input.parent_task_id.trim().is_empty() {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.missingParentTaskId",
        ));
    }
    // R5-02: Enforce the exact same transactional principal/run/subtree authority as `task.create`!
    // Never call `store.create_task` directly and bypass `create_task_for_principal`!
    let effective = parent_grant.intersect(child_requested_grant);
    for req_act in &input.requested_scope {
        if !effective.actions.contains(req_act) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.delegateScopeExceedsParent",
            ));
        }
    }

    // Normalize the alternate MCP fields into the same spec consumed by the
    // authoritative task creation primitive. They cannot override spec fields.
    let deny = delegate_budget_denied;
    let mut spec = input.spec.clone();
    let child = spec.as_object_mut().ok_or_else(deny)?;
    if let Some(scope) = input.budget_scope_key.as_deref() {
        if child
            .get("budgetScopeKey")
            .is_some_and(|v| v.as_str() != Some(scope))
        {
            return Err(deny());
        }
        store.query_budget_status(scope)?;
        child.insert("budgetScopeKey".into(), json!(scope));
    }
    if let Some(estimate) = input.estimated_nano {
        if child
            .get("estimatedTurnNano")
            .or_else(|| child.get("estimatedCostNano"))
            .is_some_and(|v| budget_amount(v) != Some(estimate))
        {
            return Err(deny());
        }
        child.insert("estimatedTurnNano".into(), json!(estimate.to_string()));
    }
    if input.strict_budget {
        child.insert("strictBudget".into(), json!(true));
    }
    super::delegate_authority::bind_peer(principal, &input.agent_id, &mut spec)?;
    let (task_id, state, seq) = store.create_task_for_principal(
        principal,
        &CreateTaskParams {
            run_id: input.run_id.clone(),
            title: input.title.clone(),
            agent_id: input.agent_id.clone(),
            parent_task_id: Some(input.parent_task_id.clone()),
            depends_on: vec![],
            spec,
            requested_scope: input.requested_scope.clone(),
            branch: None,
        },
        now,
    )?;
    Ok(DelegateTaskReceipt {
        task_id,
        state,
        effective_actions: effective.actions.into_iter().collect(),
        seq,
    })
}

fn delegate_budget_denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.delegateBudgetScopeDenied",
    )
}

fn budget_amount(v: &Value) -> Option<u128> {
    v.as_str()
        .and_then(|s| s.parse::<u128>().ok())
        .or_else(|| v.as_u64().map(u128::from))
}

/// Inherit each ancestor ceiling, not just the direct parent. A legacy child
/// missing budget fields is not an opportunity to bypass an ancestor's limit.
pub(super) fn inherit_budget(
    store: &OrchestrationStore,
    run: &str,
    parent: &str,
    spec: &Value,
) -> Result<Value, OrchestrationError> {
    let deny = delegate_budget_denied;
    let mut spec = if spec.is_null() {
        json!({})
    } else {
        spec.clone()
    };
    let child = spec.as_object_mut().ok_or_else(deny)?;
    let mut current = Some(parent.to_string());
    let mut ancestry = Vec::new();
    while let Some(id) = current.take() {
        if ancestry.len() > super::scheduler::MAX_PARENT_DEPTH as usize {
            return Err(deny());
        }
        let (raw, next): (String, Option<String>) = store
            .conn
            .query_row(
                "SELECT spec_json,parent_task_id FROM tasks WHERE id=?1 AND run_id=?2",
                params![id, run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("read delegate ancestor", e))?
            .ok_or_else(deny)?;
        let mut parent: Value = serde_json::from_str(&raw).map_err(|_| deny())?;
        if parent.is_null() {
            parent = json!({});
        }
        if !parent.is_object() {
            return Err(deny());
        }
        ancestry.push(parent);
        current = next;
    }
    // Missing legacy ancestor fields do not erase already bound fields; the
    // root's absent explicit scope denotes its actual run budget.
    let root_scope = format!("run:{run}");
    let mut scope = root_scope.as_str();
    let mut account: Option<&Value> = None;
    let mut cap: Option<u128> = None;
    let mut strict = false;
    let mut mode: Option<&str> = None;
    for (index, parent) in ancestry.iter().rev().enumerate() {
        if let Some(raw) = parent.get("budgetScopeKey") {
            let value = raw.as_str().filter(|s| !s.is_empty()).ok_or_else(deny)?;
            if index != 0 && scope != value {
                return Err(deny());
            }
            scope = value;
        }
        if let Some(value) = parent.get("accountScope") {
            if !value.as_str().is_some_and(|s| !s.trim().is_empty())
                || account.is_some_and(|bound| value != bound)
            {
                return Err(deny());
            }
            account = Some(value);
        }
        if let Some(raw) = parent.get("turnMode").filter(|v| !v.is_null()) {
            let value = raw
                .as_str()
                .filter(|s| matches!(*s, "reserve" | "strict"))
                .ok_or_else(deny)?;
            if mode != Some("strict") {
                mode = Some(value);
            }
        }
        if let Some(value) = parent.get("strictBudget") {
            strict |= value.as_bool().ok_or_else(deny)?;
        }
        if let Some(raw) = parent
            .get("estimatedTurnNano")
            .or_else(|| parent.get("estimatedCostNano"))
        {
            // Historical automation stored omitted values as null.
            if !raw.is_null() {
                let estimate = budget_amount(raw).filter(|n| *n > 0).ok_or_else(deny)?;
                cap = Some(cap.map_or(estimate, |n| n.min(estimate)));
            }
        }
    }
    if child
        .get("budgetScopeKey")
        .is_some_and(|v| v.as_str() != Some(scope))
        || child
            .get("accountScope")
            .is_some_and(|v| Some(v) != account)
    {
        return Err(deny());
    }
    child.insert("budgetScopeKey".into(), json!(scope));
    if let Some(account) = account {
        child.insert("accountScope".into(), account.clone());
    }
    if let Some(raw) = child.get("turnMode") {
        let requested = match raw.as_str() {
            Some("strict") => "strict",
            Some("reserve") => "reserve",
            _ => return Err(deny()),
        };
        if mode == Some("strict") && requested != "strict" {
            return Err(deny());
        }
        mode = Some(requested);
    }
    if let Some(mode) = mode {
        child.insert("turnMode".into(), json!(mode));
    }
    if let Some(raw) = child.get("strictBudget") {
        let requested = raw.as_bool().ok_or_else(deny)?;
        if strict && !requested {
            return Err(deny());
        }
        strict |= requested;
    }
    if strict || mode == Some("strict") {
        child.insert("strictBudget".into(), json!(true));
    }
    let primary = child
        .get("estimatedTurnNano")
        .map(|v| budget_amount(v).filter(|n| *n > 0).ok_or_else(deny))
        .transpose()?;
    let legacy = child
        .get("estimatedCostNano")
        .map(|v| budget_amount(v).filter(|n| *n > 0).ok_or_else(deny))
        .transpose()?;
    if primary.zip(legacy).is_some_and(|(a, b)| a != b) {
        return Err(deny());
    }
    let estimate = primary.or(legacy).or(cap);
    if estimate.zip(cap).is_some_and(|(n, c)| n > c) {
        return Err(deny());
    }
    child.remove("estimatedCostNano");
    if let Some(n) = estimate {
        child.insert("estimatedTurnNano".into(), json!(n.to_string()));
    }
    Ok(spec)
}

/// Cancel a parent task and cascade cancellation to all descendant delegated tasks (T2 / TASK-21c).
pub fn cancel_task_with_cascade(
    store: &mut OrchestrationStore,
    root_task_id: &str,
    now: i64,
) -> Result<Vec<String>, OrchestrationError> {
    let mut queue = vec![root_task_id.to_string()];
    let mut subtree = Vec::new();
    while let Some(tid) = queue.pop() {
        let mut stmt = store
            .conn
            .prepare("SELECT id FROM tasks WHERE parent_task_id = ?1")
            .map_err(|e| store_err("list child tasks", e))?;
        let children: Vec<String> = stmt
            .query_map([&tid], |r| r.get(0))
            .map_err(|e| store_err("map child tasks", e))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        queue.extend(children);
        subtree.push(tid);
    }
    store.cancel_task(root_task_id, now)?;
    let mut cancelled = Vec::new();
    for tid in subtree {
        let is_cancelled_or_stopping: bool = store
            .conn
            .query_row(
                "SELECT t.state = 'cancelled'
                        OR EXISTS(
                            SELECT 1 FROM dispatches d
                            WHERE d.id = t.active_dispatch_id
                              AND d.state = 'stopping' AND d.outcome = 'cancelled'
                        )
                 FROM tasks t WHERE t.id = ?1",
                [&tid],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if is_cancelled_or_stopping {
            cancelled.push(tid);
        }
    }
    Ok(cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::CreateRunParams;
    use crate::orchestration::policy::SensitivityLabel;
    use serde_json::json;
    use std::collections::BTreeSet;

    fn grant_with(actions: &[&str]) -> GrantScope {
        GrantScope {
            actions: actions
                .iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<_>>(),
            permitted_labels: [SensitivityLabel::Public].into_iter().collect(),
            permitted_destinations: ["local".into()].into_iter().collect(),
            worktree_root: None,
            expires_at_ms: 9_999_999,
            vault_epoch: 1,
        }
    }

    #[test]
    fn internal_delegate_task_attenuates_scope_checks_budget_rejects_external_mcp_and_cascades_cancel()
     {
        let mut store = OrchestrationStore::open_in_memory("gen-del").unwrap();
        let (run_id, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "Delegate".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .unwrap();
        let (parent_id, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Root".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "role": "coordinator", "budgetScopeKey": "b-run" }),
                    requested_scope: vec!["worktree:read".into(), "delegate.task".into()],
                    branch: None,
                },
                1_010,
            )
            .unwrap();
        let claimed = store.claim_next(1_012).unwrap().unwrap();
        store
            .mark_dispatch_active(&claimed.dispatch_id, 1_014)
            .unwrap();
        store.set_budget_policy("b-run", 500, None, 1_015).unwrap();

        let ext_mcp = AuthenticatedPrincipal {
            subject: "ext".into(),
            role: PrincipalRole::ExternalMcp,
            channel: "external-mcp".into(),
            device_id: None,
            run_id: Some(run_id.clone()),
            dispatch_id: Some(claimed.dispatch_id.clone()),
            epoch: Some(claimed.epoch as u64),
            audience: "external".into(),
            authenticated_at_ms: 1_020,
        };
        let coord = AuthenticatedPrincipal {
            role: PrincipalRole::Coordinator,
            channel: "internal-mcp".into(),
            ..ext_mcp.clone()
        };
        let parent_g = grant_with(&["worktree:read"]);
        let child_wide = grant_with(&["worktree:read", "worktree:write"]);

        // External MCP denied!
        assert_eq!(
            handle_internal_delegate_task(
                &mut store,
                &ext_mcp,
                &parent_g,
                &parent_g,
                &DelegateTaskInput {
                    run_id: run_id.clone(),
                    parent_task_id: parent_id.clone(),
                    title: "Sub".into(),
                    agent_id: "Codex".into(),
                    requested_scope: vec!["worktree:read".into()],
                    spec: json!({}),
                    budget_scope_key: Some("b-run".into()),
                    estimated_nano: Some(100),
                    strict_budget: true,
                },
                1_020
            )
            .unwrap_err()
            .code,
            ErrorCode::Unauthorized
        );

        // Scope escalation above parent denied!
        assert_eq!(
            handle_internal_delegate_task(
                &mut store,
                &coord,
                &parent_g,
                &child_wide,
                &DelegateTaskInput {
                    run_id: run_id.clone(),
                    parent_task_id: parent_id.clone(),
                    title: "Escalate".into(),
                    agent_id: "Codex".into(),
                    requested_scope: vec!["worktree:write".into()],
                    spec: json!({}),
                    budget_scope_key: None,
                    estimated_nano: None,
                    strict_budget: false,
                },
                1_030
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );

        // Valid delegation succeeds and reserves budget; cancelling parent cascades to child!
        let rec = handle_internal_delegate_task(
            &mut store,
            &coord,
            &parent_g,
            &parent_g,
            &DelegateTaskInput {
                run_id,
                parent_task_id: parent_id.clone(),
                title: "Safe child".into(),
                agent_id: "Codex".into(),
                requested_scope: vec!["worktree:read".into()],
                spec: json!({}),
                budget_scope_key: Some("b-run".into()),
                estimated_nano: Some(200),
                strict_budget: true,
            },
            1_040,
        )
        .unwrap();
        assert_eq!(
            store.query_budget_status("b-run").unwrap().reserved_nano,
            "200"
        );
        let cancelled = cancel_task_with_cascade(&mut store, &parent_id, 1_050).unwrap();
        assert_eq!(
            store.query_budget_status("b-run").unwrap().reserved_nano,
            "0"
        );
        assert!(cancelled.contains(&parent_id));
        assert!(cancelled.contains(&rec.task_id));
    }
}

#[cfg(test)]
mod ordinary_creation_budget_tests {
    use super::*;
    use crate::orchestration::contract::CreateRunParams;

    #[test]
    fn ordinary_coordinator_create_inherits_and_atomically_reserves_parent_budget() {
        let mut s = OrchestrationStore::open_in_memory("r31-delegation").unwrap();
        let (run, _) = s
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "bound".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1000,
            )
            .unwrap();
        let root = CreateTaskParams {
            run_id: run.clone(),
            title: "root".into(),
            agent_id: "Claude Code".into(),
            parent_task_id: None,
            depends_on: vec![],
            branch: None,
            requested_scope: vec!["delegate.task".into(), "worktree:read".into()],
            spec: json!({"role":"coordinator","budgetScopeKey":"parent-budget",
                        "estimatedTurnNano":"80","strictBudget":true,"turnMode":"reserve"}),
        };
        let (parent, _, _) = s.create_task(&root, 1001).unwrap();
        let d = s.claim_next(1002).unwrap().unwrap();
        s.mark_dispatch_active(&d.dispatch_id, 1003).unwrap();
        s.set_budget_policy("parent-budget", 100, None, 1004)
            .unwrap();
        let coord = AuthenticatedPrincipal {
            subject: format!("coordinator:{parent}"),
            role: PrincipalRole::Coordinator,
            channel: "cli".into(),
            device_id: None,
            run_id: Some(run.clone()),
            dispatch_id: Some(d.dispatch_id),
            epoch: Some(1),
            audience: "cli".into(),
            authenticated_at_ms: 1003,
        };
        let mut child = CreateTaskParams {
            title: "child".into(),
            agent_id: "Codex".into(),
            requested_scope: vec!["worktree:read".into()],
            spec: json!({"budgetScopeKey":"wrong","estimatedTurnNano":"1"}),
            ..root
        };
        assert_eq!(
            s.create_task_for_principal(&coord, &child, 1005)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
        child.spec = json!({"estimatedCostNano":"81"});
        assert_eq!(
            s.create_task_for_principal(&coord, &child, 1006)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
        child.spec = json!({});
        let (id, _, _) = s.create_task_for_principal(&coord, &child, 1007).unwrap();
        assert_eq!(
            s.query_budget_status("parent-budget")
                .unwrap()
                .reserved_nano,
            "80"
        );
        let spec: String = s
            .conn
            .query_row("SELECT spec_json FROM tasks WHERE id=?1", [&id], |r| {
                r.get(0)
            })
            .unwrap();
        let spec: Value = serde_json::from_str(&spec).unwrap();
        assert_eq!(spec["estimatedTurnNano"], "80");
        assert_eq!(spec["turnMode"], "reserve");
        assert_eq!(spec["strictBudget"], true);
        assert_eq!(
            s.create_task_for_principal(&coord, &child, 1008)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
        let children: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE parent_task_id=?1",
                [&parent],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(children, 1, "denied child must not be committed");
        s.cancel_task(&id, 1009).unwrap();
        assert_eq!(
            s.query_budget_status("parent-budget")
                .unwrap()
                .reserved_nano,
            "0"
        );
    }
}
