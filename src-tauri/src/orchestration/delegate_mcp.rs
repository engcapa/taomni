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
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

    let (task_id, state, seq) = store.create_task_for_principal(
        principal,
        &CreateTaskParams {
            run_id: input.run_id.clone(),
            title: input.title.clone(),
            agent_id: input.agent_id.clone(),
            parent_task_id: Some(input.parent_task_id.clone()),
            depends_on: vec![],
            spec: input.spec.clone(),
            requested_scope: input.requested_scope.clone(),
            branch: None,
        },
        now,
    )?;

    // Optional budget pre-reservation bound to the delegated task.
    if let Some(ref scope_key) = input.budget_scope_key {
        if let Err(err) = store.reserve_budget_turn(
            scope_key,
            &task_id,
            "delegate-init",
            input.estimated_nano,
            input.strict_budget,
            now,
        ) {
            let _ = store.cancel_task(&task_id, now);
            return Err(err);
        }
    }

    Ok(DelegateTaskReceipt {
        task_id,
        state,
        effective_actions: effective.actions.into_iter().collect(),
        seq,
    })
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
                    spec: json!({ "role": "coordinator" }),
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
        let cancelled = cancel_task_with_cascade(&mut store, &parent_id, 1_050).unwrap();
        assert!(cancelled.contains(&parent_id));
        assert!(cancelled.contains(&rec.task_id));
    }
}
