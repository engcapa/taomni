//! Single-writer serialized orchestration state machine (§4.1–§4.5, O1–O2, T1).

use super::contract::{CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use uuid::Uuid;

pub const MAX_PARENT_DEPTH: i64 = 4;
pub const CIRCUIT_BREAKER_STREAK: i64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedDispatch {
    pub dispatch_id: String,
    pub task_id: String,
    pub run_id: String,
    pub attempt_seq: i64,
    pub epoch: i64,
    pub resumed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdempotencyCheck {
    Proceed,
    InFlight,
    Cached(Value),
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub(super) fn slugify(input: &str) -> String {
    let s: String = input
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "task".to_string()
    } else {
        trimmed.chars().take(28).collect()
    }
}

impl OrchestrationStore {
    pub fn idempotency_check(
        &self,
        principal_id: &str,
        command: &str,
        request_id: &str,
        canonical_args: &Value,
        now: i64,
    ) -> Result<IdempotencyCheck, OrchestrationError> {
        let args_hash = sha256_hex(&canonical_args.to_string());
        let existing: Option<(String, String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT args_hash, state, receipt_json FROM idempotency_keys
                 WHERE generation = ?1 AND principal_id = ?2 AND command = ?3 AND request_id = ?4",
                params![self.generation, principal_id, command, request_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("idempotency lookup failed", e))?;

        if let Some((stored_hash, state, receipt_json)) = existing {
            if stored_hash != args_hash {
                return Err(OrchestrationError::new(
                    ErrorCode::IdempotencyParamMismatch,
                    false,
                    "orch.error.idempotencyParamMismatch",
                ));
            }
            if state == "committed" {
                if let Some(raw) = receipt_json {
                    let val: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    return Ok(IdempotencyCheck::Cached(val));
                }
            }
            return Ok(IdempotencyCheck::InFlight);
        }

        let expires_at = now + 24 * 3600 * 1000;
        self.conn
            .execute(
                "INSERT INTO idempotency_keys
                 (generation, principal_id, command, request_id, args_hash, state, expires_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'in_flight', ?6, ?7)",
                params![
                    self.generation,
                    principal_id,
                    command,
                    request_id,
                    args_hash,
                    expires_at,
                    now
                ],
            )
            .map_err(|e| store_err("idempotency insert failed", e))?;
        Ok(IdempotencyCheck::Proceed)
    }

    pub fn idempotency_commit(
        &self,
        principal_id: &str,
        command: &str,
        request_id: &str,
        entity_ref: &str,
        receipt: &Value,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "UPDATE idempotency_keys SET state = 'committed', entity_ref = ?5, receipt_json = ?6
                 WHERE generation = ?1 AND principal_id = ?2 AND command = ?3 AND request_id = ?4",
                params![
                    self.generation,
                    principal_id,
                    command,
                    request_id,
                    entity_ref,
                    receipt.to_string()
                ],
            )
            .map_err(|e| store_err("idempotency commit failed", e))?;
        Ok(())
    }

    pub fn create_run(
        &mut self,
        coordinator_principal: &str,
        params: &CreateRunParams,
        now: i64,
    ) -> Result<(String, u64), OrchestrationError> {
        if params.objective.trim().is_empty() || params.project_id.trim().is_empty() {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidRunInput",
            ));
        }
        let run_id = format!("run-{}", Uuid::new_v4().simple());
        let policy_version = params
            .policy_ref
            .clone()
            .unwrap_or_else(|| "supervised.v1".to_string());
        self.conn
            .execute(
                "INSERT INTO runs (id, project_id, base_ref, objective, coordinator_principal, lead_agent, policy_version, state, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', ?8)",
                params![
                    run_id,
                    params.project_id.trim(),
                    params.base_ref.trim(),
                    params.objective.trim(),
                    coordinator_principal,
                    params.lead_agent.trim(),
                    policy_version,
                    now
                ],
            )
            .map_err(|e| store_err("create run failed", e))?;
        let seq = self
            .append_event(
                Some(&run_id),
                &run_id,
                1,
                "run.created",
                &json!({
                    "runId": run_id,
                    "projectId": params.project_id.trim(),
                    "baseRef": params.base_ref.trim(),
                    "objective": params.objective.trim(),
                    "leadAgent": params.lead_agent.trim(),
                    "state": "active"
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((run_id, seq))
    }

    pub fn archive_run(&mut self, run_id: &str, now: i64) -> Result<u64, OrchestrationError> {
        // A direct store caller needs the same transaction as the writer:
        // the eligibility read, archived state, history erase and event
        // must never be separated by another writer.
        if self.conn.is_autocommit() {
            return self.atomic(|store| store.archive_run(run_id, now));
        }
        let active_tasks: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE run_id = ?1 AND state NOT IN ('completed','failed','cancelled','circuit_broken')",
                params![run_id],
                |row| row.get(0),
            )
            .map_err(|e| store_err("archive check tasks failed", e))?;
        let unknown_effects: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM effects WHERE run_id = ?1 AND state IN ('prepared','dispatched','unknown')",
                params![run_id],
                |row| row.get(0),
            )
            .map_err(|e| store_err("archive check effects failed", e))?;
        // Abandon deliberately marks the task failed while retaining the
        // old attempt pointer and any occupied slot. Failed Task state is
        // not proof that its process has stopped. Only ordinary settled
        // attempts or the original, actually verified fenced-exit receipt
        // can pass this archive boundary. The latter stays fenced and
        // quarantined; archival is not reclamation or recovery authority.
        let unresolved_dispatches: bool = self
            .conn
            .query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
                     WHERE t.run_id=?1 AND (d.slot_held!=0 OR
                         (NOT (d.state='settled' AND d.settled_at IS NOT NULL)
                          AND NOT EXISTS(SELECT 1 FROM fenced_dispatch_exits f
                              WHERE {} AND f.confirmed_at_ms<=?2))))",
                    super::budget_actor_recovery::FENCED_EXIT
                ),
                params![run_id, now],
                |row| row.get(0),
            )
            .map_err(|e| store_err("archive check unresolved actors failed", e))?;
        if active_tasks > 0
            || unknown_effects > 0
            || unresolved_dispatches
            || self.has_unresolved_waits(run_id)?
        {
            return Err(OrchestrationError::new(
                ErrorCode::RunBusy,
                false,
                "orch.error.runBusy",
            ));
        }
        let changed = self
            .conn
            .execute(
                "UPDATE runs SET state = 'archived', settled_at = COALESCE(settled_at, ?2) WHERE id = ?1",
                params![run_id, now],
            )
            .map_err(|e| store_err("archive run failed", e))?;
        if changed == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.runNotFound",
            ));
        }
        super::history_index::forget_run(self, run_id)?;
        self.append_event(
            Some(run_id),
            run_id,
            2,
            "run.archived",
            &json!({ "runId": run_id, "state": "archived" }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    /// Core-authoritative task creation for wire callers (R4-03):
    /// - Only `PrincipalRole::Human` may create root tasks or assign `role = 'coordinator'`.
    /// - `PrincipalRole::Coordinator` has its parent task resolved authoritatively by Core inside
    ///   the write transaction, always inherits subset/depth checks, and can never mint a privileged root.
    pub fn create_task_for_principal(
        &mut self,
        principal: &super::contract::AuthenticatedPrincipal,
        params: &CreateTaskParams,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        use super::contract::PrincipalRole;
        // Directory enumeration and dependency discovery require a desktop-approved scoped plan.
        // A task spec or a coordinator's inherited scope is not that receipt.
        if params.requested_scope.iter().any(|s| {
            matches!(
                s.as_str(),
                super::file_stat::LIST
                    | super::worker_sessions::SELECTED_LIST
                    | super::worker_sessions::INCLUDE_GRAPH
            )
        }) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.invalidApprovedScope",
            ));
        }
        if params.spec.get("originTaskId").is_some()
            || params.spec.get("originRunId").is_some()
            || params.spec["kind"].as_str() == Some("review_revision")
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.invalidDependency",
            ));
        }
        if params.spec.get("subCoordinator").is_some() || params.spec.get("delegateUnder").is_some()
        {
            return Err(super::delegate_plan::subplan::denied());
        }
        match principal.role {
            PrincipalRole::Human => {
                let role = if params.parent_task_id.is_none()
                    && params.spec.get("role").and_then(Value::as_str) == Some("coordinator")
                {
                    "coordinator"
                } else {
                    "worker"
                };
                if let Some(parent) = params.parent_task_id.as_deref() {
                    if super::delegate_plan::subplan::nested(self, parent)? {
                        return Err(super::delegate_plan::subplan::denied());
                    }
                    self.create_delegated_task(params, None, now)
                } else {
                    self.create_task_with_role(params, role, now)
                }
            }
            PrincipalRole::Coordinator => {
                let caller = super::authority::resolve_bound_caller(self, principal)?;
                if params.run_id != caller.run_id {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.crossRunDenied",
                    ));
                }
                if params.spec.get("role").and_then(Value::as_str) == Some("coordinator") {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.cannotCreatePrivilegedRoot",
                    ));
                }
                let effective_parent = match params.parent_task_id.as_deref() {
                    None => caller.task_id.clone(),
                    Some(pid) => {
                        if !super::authority::is_task_in_subtree(
                            self,
                            &caller.run_id,
                            &caller.task_id,
                            pid,
                        )? {
                            return Err(OrchestrationError::new(
                                ErrorCode::ScopeDenied,
                                false,
                                "orch.error.crossSubtreeParent",
                            ));
                        }
                        pid.to_string()
                    }
                };
                for dep in &params.depends_on {
                    super::authority::verify_actor_controls_task(self, principal, dep)?;
                }
                super::delegate_plan::subplan::leaf(self, principal, &caller, params, now)?;
                let grant_id = super::authority::delegation_grant(
                    self,
                    &caller,
                    &params.requested_scope,
                    now,
                )?;
                let mut enforced = params.clone();
                enforced.parent_task_id = Some(effective_parent);
                self.create_delegated_task(&enforced, Some(&grant_id), now)
            }
            _ => Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.roleDenied",
            )),
        }
    }

    /// Single transactional primitive for wire task.create and internal MCP.
    /// The durable creation, parent grant and all initial budget holds succeed
    /// together, including standalone callers without a service transaction.
    fn create_delegated_task(
        &mut self,
        params: &CreateTaskParams,
        grant_id: Option<&str>,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        let parent = params.parent_task_id.as_deref().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.missingParentTaskId",
            )
        })?;
        let mut enforced = params.clone();
        enforced.spec =
            super::delegate_mcp::inherit_budget(self, &params.run_id, parent, &params.spec)?;
        self.conn
            .execute_batch("SAVEPOINT create_delegation")
            .map_err(|e| store_err("begin delegated task", e))?;
        let result = (|| {
            let result = self.create_task_with_role(&enforced, "worker", now)?;
            if let Some(grant) = grant_id {
                self.conn
                    .execute(
                        "INSERT INTO delegated_tasks(task_id,grant_id) VALUES (?1,?2)",
                        params![result.0, grant],
                    )
                    .map_err(|e| store_err("bind delegation", e))?;
                super::delegate_plan::subplan::unused::consume(
                    self, parent, &result.0, grant, now,
                )?;
            }
            if !self.reserve_dispatch_budget_if_configured(
                &params.run_id,
                &result.0,
                &result.0,
                "delegate-init",
                now,
            )? {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.budgetExceeded",
                ));
            }
            Ok(result)
        })();
        self.conn
            .execute_batch(if result.is_ok() {
                "RELEASE create_delegation"
            } else {
                "ROLLBACK TO create_delegation; RELEASE create_delegation"
            })
            .map_err(|e| store_err("finish delegated task", e))?;
        result
    }

    pub(super) fn create_subcoordinator(
        &mut self,
        principal: &super::contract::AuthenticatedPrincipal,
        params: &CreateTaskParams,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        super::delegate_plan::subplan::create(self, principal, params, now, |s, p, grant| {
            s.create_delegated_task(p, Some(grant), now)
        })
    }

    pub fn create_task(
        &mut self,
        params: &CreateTaskParams,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        let role = if params.parent_task_id.is_none()
            && params.spec.get("role").and_then(Value::as_str) == Some("coordinator")
        {
            "coordinator"
        } else {
            "worker"
        };
        self.create_task_with_role(params, role, now)
    }

    fn create_task_with_role(
        &mut self,
        params: &CreateTaskParams,
        authoritative_role: &str,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        let run_state: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM runs WHERE id = ?1",
                params![params.run_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup run failed", e))?;
        if run_state.as_deref() != Some("active") {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.runNotActive",
            ));
        }

        let depth = if let Some(parent_id) = params.parent_task_id.as_deref() {
            let parent_row: Option<(String, i64, String)> = self
                .conn
                .query_row(
                    "SELECT run_id, depth, requested_scope_json FROM tasks WHERE id = ?1",
                    params![parent_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(|e| store_err("lookup parent task failed", e))?;
            let Some((parent_run, parent_depth, parent_scope)) = parent_row else {
                return Err(OrchestrationError::new(
                    ErrorCode::NotFound,
                    false,
                    "orch.error.parentNotFound",
                ));
            };
            if parent_run != params.run_id {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.crossRunParent",
                ));
            }
            let scope: Vec<String> = serde_json::from_str(&parent_scope).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.invalidParentScope",
                )
            })?;
            if params
                .requested_scope
                .iter()
                .any(|action| !scope.contains(action))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.exceedsParentScope",
                ));
            }
            if parent_depth + 1 > MAX_PARENT_DEPTH {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.maxDepthExceeded",
                ));
            }
            parent_depth + 1
        } else {
            0
        };

        for dep_id in &params.depends_on {
            let dep_run: Option<String> = self
                .conn
                .query_row(
                    "SELECT run_id FROM tasks WHERE id = ?1",
                    params![dep_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| store_err("lookup dep task failed", e))?;
            if dep_run.as_deref() != Some(params.run_id.as_str()) {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidDependency",
                ));
            }
        }

        let task_id = format!("task-{}", Uuid::new_v4().simple());
        if self.would_create_cycle(&task_id, &params.depends_on)? {
            return Err(OrchestrationError::new(
                ErrorCode::DagCycle,
                false,
                "orch.error.dagCycle",
            ));
        }

        let all_deps_done = self.all_deps_completed(&params.depends_on)?;
        let initial_state = if all_deps_done { "ready" } else { "pending" };
        let ready_seq = if all_deps_done {
            self.next_ready_seq()?
        } else {
            0
        };
        let branch = params
            .branch
            .clone()
            .unwrap_or_else(|| format!("task/{}", slugify(&params.title)));

        self.conn
            .execute(
                "INSERT INTO tasks
                 (id, run_id, parent_task_id, title, agent_id, branch, spec_json, requested_scope_json,
                  state, ready_seq, depth, revision, created_at, updated_at, role)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, ?12, ?12, ?13)",
                params![
                    task_id,
                    params.run_id,
                    params.parent_task_id,
                    params.title.trim(),
                    params.agent_id.trim(),
                    branch,
                    params.spec.to_string(),
                    serde_json::to_string(&params.requested_scope).unwrap_or_else(|_| "[]".into()),
                    initial_state,
                    ready_seq,
                    depth,
                    now,
                    authoritative_role
                ],
            )
            .map_err(|e| store_err("insert task failed", e))?;

        for dep_id in &params.depends_on {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO task_deps(task_id, depends_on_task_id) VALUES (?1, ?2)",
                    params![task_id, dep_id],
                )
                .map_err(|e| store_err("insert task_dep failed", e))?;
        }

        let seq = self
            .append_event(
                Some(&params.run_id),
                &task_id,
                1,
                if initial_state == "ready" {
                    "task.ready"
                } else {
                    "task.created"
                },
                &json!({
                    "taskId": task_id,
                    "runId": params.run_id,
                    "title": params.title.trim(),
                    "agentId": params.agent_id.trim(),
                    "state": initial_state,
                    "branch": branch
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((task_id, initial_state.to_string(), seq))
    }

    pub fn add_dependency(
        &mut self,
        task_id: &str,
        depends_on_task_id: &str,
    ) -> Result<(), OrchestrationError> {
        if task_id == depends_on_task_id
            || self.would_create_cycle(task_id, &[depends_on_task_id.to_string()])?
        {
            return Err(OrchestrationError::new(
                ErrorCode::DagCycle,
                false,
                "orch.error.dagCycle",
            ));
        }
        self.conn
            .execute(
                "INSERT OR IGNORE INTO task_deps(task_id, depends_on_task_id) VALUES (?1, ?2)",
                params![task_id, depends_on_task_id],
            )
            .map_err(|e| store_err("add dependency failed", e))?;
        Ok(())
    }

    pub(super) fn settle_terminal_run(
        &mut self,
        run: &str,
        now: i64,
    ) -> Result<Option<u64>, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|store| store.settle_terminal_run(run, now));
        }
        if self.has_unresolved_waits(run)? {
            return Ok(None);
        }
        let closed=self.conn.execute(
            "UPDATE runs SET state='settled',settled_at=?2 WHERE id=?1 AND state='active'
             AND NOT EXISTS(SELECT 1 FROM tasks WHERE run_id=?1 AND (active_dispatch_id IS NOT NULL
                 OR state NOT IN ('completed','cancelled','failed','circuit_broken')))
             AND NOT EXISTS(SELECT 1 FROM effects WHERE run_id=?1 AND state IN ('prepared','dispatched','unknown'))
             AND NOT EXISTS(SELECT 1 FROM gates WHERE run_id=?1 AND state='open')
             AND NOT EXISTS(SELECT 1 FROM approvals WHERE run_id=?1 AND state='open')",params![run,now])
             .map_err(|e|store_err("settle terminal run",e))?;
        if closed == 0 {
            return Ok(None);
        }
        self.append_event(Some(run), run, 2, "run.settled", &json!({"runId":run}), now)
            .map(Some)
            .map_err(|e| store_msg_err(&e))
    }

    /// Reopen only an explicitly retried, settled Run. Never reactivate an
    /// archived or restored/frozen Run, nor reset previous attempt history.
    pub(super) fn reopen_settled_run_for_retry(
        &mut self,
        run: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let changed = self
            .conn
            .execute(
                "UPDATE runs SET state='active',settled_at=NULL WHERE id=?1 AND state='settled'
                 AND NOT EXISTS(SELECT 1 FROM tasks WHERE run_id=?1
                      AND json_type(spec_json,'$.cancelledBy') IS NOT NULL)",
                [run],
            )
            .map_err(|e| store_err("reopen settled run for retry", e))?;
        if changed != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.runNotActive",
            ));
        }
        self.append_event(
            Some(run),
            run,
            1,
            "run.reopened",
            &json!({"runId":run,"state":"active","reason":"explicit_retry"}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        Ok(())
    }

    pub(crate) fn next_ready_seq(&self) -> Result<i64, OrchestrationError> {
        let max_seq: Option<i64> = self
            .conn
            .query_row("SELECT MAX(ready_seq) FROM tasks", [], |r| r.get(0))
            .map_err(|e| store_err("next ready_seq failed", e))?;
        Ok(max_seq.unwrap_or(0) + 1)
    }

    fn all_deps_completed(&self, deps: &[String]) -> Result<bool, OrchestrationError> {
        for dep in deps {
            let state: Option<String> = self
                .conn
                .query_row("SELECT state FROM tasks WHERE id = ?1", params![dep], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(|e| store_err("check dep state failed", e))?;
            if state.as_deref() != Some("completed") {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn would_create_cycle(
        &self,
        task_id: &str,
        new_deps: &[String],
    ) -> Result<bool, OrchestrationError> {
        let mut visited = HashSet::new();
        let mut queue: VecDeque<String> = new_deps.iter().cloned().collect();
        while let Some(curr) = queue.pop_front() {
            if curr == task_id {
                return Ok(true);
            }
            if !visited.insert(curr.clone()) {
                continue;
            }
            let mut stmt = self
                .conn
                .prepare("SELECT depends_on_task_id FROM task_deps WHERE task_id = ?1")
                .map_err(|e| store_err("cycle check prepare failed", e))?;
            let nexts: Vec<String> = stmt
                .query_map(params![curr], |r| r.get(0))
                .map_err(|e| store_err("cycle check query failed", e))?
                .filter_map(Result::ok)
                .collect();
            for n in nexts {
                queue.push_back(n);
            }
        }
        Ok(false)
    }
}

pub(crate) fn store_err(context: &str, err: rusqlite::Error) -> OrchestrationError {
    let msg = format!("{context}: {err}");
    let code = if msg.contains("locked") || msg.contains("busy") {
        ErrorCode::StoreBusy
    } else {
        ErrorCode::Conflict
    };
    OrchestrationError::new(code, code == ErrorCode::StoreBusy, "orch.error.store")
        .with_details(json!({ "reason": msg }))
}

pub(crate) fn store_msg_err(msg: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.store")
        .with_details(json!({ "reason": msg }))
}
