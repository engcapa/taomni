//! Review follow-ups keep the financing of the actual reviewed task, even
//! when reopening the settled Run is prohibited and a new Run is required.
use super::contract::{ErrorCode, OrchestrationError};
use super::delegate_mcp::inherit_budget;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::HashSet;

const MAX_LINEAGE_NODES: usize = 256;

#[derive(Clone)]
struct Node {
    id: String,
    run: String,
    parent: Option<String>,
    state: String,
    spec: Value,
    revision_origin: Option<String>,
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.delegateBudgetScopeDenied",
    )
}

fn node(store: &OrchestrationStore, task: &str) -> Result<Node, OrchestrationError> {
    let (run, parent, state, raw, revision_origin) = store
        .conn
        .query_row(
            "SELECT t.run_id,t.parent_task_id,t.state,t.spec_json,r.origin_id
             FROM tasks t LEFT JOIN revision_origins r ON r.task_id=t.id WHERE t.id=?1",
            [task],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| store_err("resolve revision budget origin", e))?
        .ok_or_else(denied)?;
    Ok(Node {
        id: task.into(),
        run,
        parent,
        state,
        spec: serde_json::from_str(&raw).map_err(|_| denied())?,
        revision_origin,
    })
}

#[derive(Default)]
struct Walk {
    visiting: HashSet<String>,
    visited: HashSet<String>,
    origin_ids: HashSet<String>,
    origins: Vec<Node>,
}

impl Walk {
    fn add_origin(&mut self, origin: &Node) {
        if self.origin_ids.insert(origin.id.clone()) {
            self.origins.push(origin.clone());
        }
    }

    fn visit(
        &mut self,
        store: &OrchestrationStore,
        current: Node,
    ) -> Result<(), OrchestrationError> {
        if self.visited.contains(&current.id) {
            return Ok(());
        }
        if self.visiting.len() + self.visited.len() >= MAX_LINEAGE_NODES
            || !self.visiting.insert(current.id.clone())
        {
            return Err(denied());
        }
        if let Some(origin_id) = &current.revision_origin {
            let origin = node(store, origin_id)?;
            // A caller-supplied spec is not authority. The durable relation
            // must match the original Core-generated follow-up and task state.
            if current.spec["kind"] != "review_revision"
                || current.spec["originTaskId"] != origin.id
                || current.spec["originRunId"] != origin.run
                || origin.state != "completed"
                || if current.run == origin.run {
                    current.parent.as_deref() != Some(origin.id.as_str())
                } else {
                    current.parent.is_some()
                }
            {
                return Err(denied());
            }
            self.add_origin(&origin);
            self.visit(store, origin)?;
        } else if current.spec["kind"] == "review_revision" {
            return Err(denied());
        }
        if let Some(parent) = &current.parent {
            let parent = node(store, parent)?;
            if parent.run != current.run {
                return Err(denied());
            }
            self.visit(store, parent)?;
        }
        self.visiting.remove(&current.id);
        self.visited.insert(current.id);
        Ok(())
    }
}

pub(super) struct OriginScope {
    pub run: String,
    pub explicit: String,
    pub trigger: Option<String>,
}

/// Preserve the closest origin's explicit scope, narrow turn constraints
/// against every historic origin, and retain other applicable origin ceilings
/// separately. Legacy contradictory funding is blocked, never silently freed.
fn bind(
    store: &OrchestrationStore,
    origins: &[Node],
    spec: &Value,
    cross_run: bool,
) -> Result<(Value, Vec<OriginScope>), OrchestrationError> {
    let mut bound = spec.clone();
    let mut scopes = Vec::new();
    for (index, origin) in origins.iter().enumerate() {
        let origin_spec = inherit_budget(store, &origin.run, &origin.id, &json!({}))?;
        let explicit = origin_spec["budgetScopeKey"]
            .as_str()
            .ok_or_else(denied)?
            .to_owned();
        scopes.push(OriginScope {
            run: origin.run.clone(),
            explicit,
            trigger: origin.spec["triggerId"].as_str().map(str::to_owned),
        });
        if index == 0 {
            bound = inherit_budget(store, &origin.run, &origin.id, &bound)?;
        } else {
            let fields = bound.as_object_mut().ok_or_else(denied)?;
            let primary = fields.remove("budgetScopeKey").ok_or_else(denied)?;
            let account = fields.remove("accountScope");
            // An older Run's different explicit policy is additive, not an
            // alternative. Check its mode/estimate/strict constraints without
            // trying to overwrite the closest origin's bound policy key.
            bound = inherit_budget(store, &origin.run, &origin.id, &bound)?;
            let fields = bound.as_object_mut().ok_or_else(denied)?;
            fields.insert("budgetScopeKey".into(), primary);
            fields.remove("accountScope");
            if let Some(account) = account {
                fields.insert("accountScope".into(), account);
            }
        }
    }
    // The old task's accountScope is merely usage correlation, not proof of
    // the new execution's paid identity. Real account policies remain applied
    // conservatively independently of this label.
    if cross_run && let Some(fields) = bound.as_object_mut() {
        fields.remove("accountScope");
    }
    Ok((bound, scopes))
}

/// Called prior to creating the new Run so malformed inherited funding
/// cannot strand an empty follow-up Run or mutate the settled origin.
pub(super) fn bind_new_followup(
    store: &OrchestrationStore,
    origin_id: &str,
    spec: &Value,
    cross_run: bool,
) -> Result<Value, OrchestrationError> {
    let origin = node(store, origin_id)?;
    let mut walk = Walk::default();
    walk.add_origin(&origin);
    walk.visit(store, origin)?;
    bind(store, &walk.origins, spec, cross_run).map(|(bound, _)| bound)
}

/// Revalidate saved and legacy revision tasks at every dispatch/resume. Walk
/// actual parentage too, so a new descendant cannot escape a previous Run.
pub(super) fn bind_for_dispatch(
    store: &OrchestrationStore,
    task: &str,
    run: &str,
    spec: &Value,
) -> Result<(Value, Vec<OriginScope>), OrchestrationError> {
    let current = node(store, task)?;
    if current.run != run {
        return Err(denied());
    }
    let mut walk = Walk::default();
    walk.visit(store, current)?;
    let cross_run = walk.origins.iter().any(|origin| origin.run != run);
    bind(store, &walk.origins, spec, cross_run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::budget_store::build_budget_scope_key;
    use crate::orchestration::contract::{
        CreateRunParams, CreateTaskParams, WorkerDoneParams, WorkerOutcome,
    };

    fn original(store: &mut OrchestrationStore, spec: Value) -> (String, String) {
        let (run, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "review".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1000,
            )
            .unwrap();
        let (task, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: run.clone(),
                    title: "origin".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    branch: None,
                    requested_scope: vec!["worktree:read".into()],
                    spec,
                },
                1001,
            )
            .unwrap();
        (run, task)
    }

    fn complete(store: &mut OrchestrationStore, task: &str, dispatch: &str, now: i64) {
        store.mark_dispatch_active(dispatch, now).unwrap();
        store
            .worker_done(
                &WorkerDoneParams {
                    task_id: task.into(),
                    dispatch_id: dispatch.into(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                now + 1,
            )
            .unwrap();
        store.confirm_stop(dispatch, now + 2).unwrap();
        let run = node(store, task).unwrap().run;
        store.settle_terminal_run(&run, now + 3).unwrap();
        let state: String = store
            .conn
            .query_row("SELECT state FROM runs WHERE id=?1", [&run], |r| r.get(0))
            .unwrap();
        assert_eq!(state, "settled");
    }

    #[test]
    fn settled_review_revision_cannot_escape_origin_run_or_composite_budget() {
        let mut store = OrchestrationStore::open_in_memory("revision-finance").unwrap();
        let spec = json!({
            "budgetScopeKey":"original-custom",
            "estimatedTurnNano":"60",
            "turnMode":"reserve",
            "strictBudget":true,
            "accountScope":"unverified-origin-label"
        });
        let (origin_run, original) = original(&mut store, spec.clone());
        let run_scope = format!("run:{origin_run}");
        let composite = build_budget_scope_key("paid", "claude-code", "local", &origin_run, None);
        for (key, amount) in [
            (run_scope.as_str(), 100),
            ("original-custom", 1000),
            (composite.as_str(), 1000),
        ] {
            store.set_budget_policy(key, amount, None, 1002).unwrap();
        }
        let initial = store.claim_next(1003).unwrap().unwrap();
        complete(&mut store, &original, &initial.dispatch_id, 1004);
        assert_eq!(
            store.query_budget_status(&run_scope).unwrap().unknown_nano,
            "60"
        );
        let (followup, _) = store
            .create_followup_revision_task(&original, "snap", "batch", 1008)
            .unwrap();
        let first = node(&store, &followup).unwrap();
        assert_ne!(first.run, origin_run);
        assert_eq!(first.spec["budgetScopeKey"], "original-custom");
        assert_eq!(first.spec["estimatedTurnNano"], "60");
        assert_eq!(first.spec["turnMode"], "reserve");
        assert_eq!(first.spec["strictBudget"], true);
        assert!(first.spec.get("accountScope").is_none());
        assert!(store.claim_next(1009).unwrap().is_none());
        assert_eq!(node(&store, &original).unwrap().spec, spec);

        // The owner explicitly increases the original ceiling. The new
        // Run's own funding remains an additional independent limit.
        store
            .set_budget_policy(&run_scope, 200, None, 1010)
            .unwrap();
        let first_scope = format!("run:{}", first.run);
        store
            .set_budget_policy(&first_scope, 100, None, 1011)
            .unwrap();
        let claim = store.claim_next(1012).unwrap().unwrap();
        assert_eq!(claim.task_id, followup);
        for key in [&run_scope, &composite, &first_scope] {
            assert_eq!(store.query_budget_status(key).unwrap().reserved_nano, "60");
        }
        complete(&mut store, &followup, &claim.dispatch_id, 1013);

        // A revision-of-a-revision still depends on the intermediate
        // Run's budget as well as the oldest Run/custom/composite policies.
        let (second_id, _) = store
            .create_followup_revision_task(&followup, "snap-2", "batch-2", 1017)
            .unwrap();
        assert_ne!(node(&store, &second_id).unwrap().run, first.run);
        assert!(store.claim_next(1018).unwrap().is_none());
        store
            .set_budget_policy(&first_scope, 200, None, 1019)
            .unwrap();
        assert_eq!(store.claim_next(1020).unwrap().unwrap().task_id, second_id);
        for key in [&run_scope, &composite, &first_scope] {
            assert_eq!(store.query_budget_status(key).unwrap().reserved_nano, "60");
        }
    }

    #[test]
    fn legacy_followup_without_estimate_waits_for_real_funding_and_rechecks_origin() {
        let mut store = OrchestrationStore::open_in_memory("legacy-revision").unwrap();
        let (origin_run, original) = original(&mut store, json!({}));
        let initial = store.claim_next(1002).unwrap().unwrap();
        complete(&mut store, &original, &initial.dispatch_id, 1003);
        let (followup, _) = store
            .create_followup_revision_task(&original, "snap", "batch", 1007)
            .unwrap();
        let fresh = node(&store, &followup).unwrap();
        // Reproduce a previously persisted R30 follow-up without inherited
        // financing. The origin relation was durable even in that version.
        store
            .conn
            .execute(
                "UPDATE tasks SET spec_json=json_remove(spec_json,'$.budgetScopeKey') WHERE id=?1",
                [&followup],
            )
            .unwrap();
        let origin_scope = format!("run:{origin_run}");
        store
            .set_budget_policy(&origin_scope, 100, None, 1008)
            .unwrap();
        assert!(store.claim_next(1009).unwrap().is_none());
        let funded = format!("run:{}", fresh.run);
        super::super::run_budget::configure(
            &mut store,
            &funded,
            100,
            &json!({"turnNano":"20","turnMode":"reserve"}),
        )
        .unwrap();
        store.set_budget_policy(&funded, 100, None, 1010).unwrap();
        assert_eq!(store.claim_next(1011).unwrap().unwrap().task_id, followup);
        for key in [&origin_scope, &funded] {
            assert_eq!(store.query_budget_status(key).unwrap().reserved_nano, "20");
        }
    }

    #[test]
    fn a_revision_cannot_replace_its_core_bound_origin_with_self_reported_run() {
        let mut store = OrchestrationStore::open_in_memory("revision-origin").unwrap();
        let (_, original) = original(&mut store, json!({}));
        let claim = store.claim_next(1002).unwrap().unwrap();
        complete(&mut store, &original, &claim.dispatch_id, 1003);
        let (followup, _) = store
            .create_followup_revision_task(&original, "snap", "batch", 1007)
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE tasks SET spec_json=json_set(spec_json,'$.originRunId','other-run') WHERE id=?1",
                [&followup],
            )
            .unwrap();
        assert!(store.claim_next(1008).unwrap().is_none());
        assert!(
            store
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM budget_blocks WHERE task_id=?1)",
                    [&followup],
                    |r| r.get::<_, bool>(0)
                )
                .unwrap()
        );
    }
}
