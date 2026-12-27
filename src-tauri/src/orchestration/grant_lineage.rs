//! Live, bounded ancestry of a runtime grant. Each child remains constrained by
//! every ancestor, not just the immediate delegation ceiling.
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{MAX_PARENT_DEPTH, store_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Serialize)]
struct GrantRow {
    id: String,
    parent: Option<String>,
    version: String,
    epoch: i64,
    expires_at: i64,
    actions: BTreeSet<String>,
    labels: BTreeSet<String>,
    destinations: BTreeSet<String>,
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Unauthorized,
        false,
        "orch.error.grantRevokedOrExpired",
    )
}

/// Also returns an opaque binding for domain idempotency. Changes to any
/// ancestor's authority invalidate earlier protected receipts.
pub(super) fn live_binding(
    store: &OrchestrationStore,
    run_id: &str,
    grant_id: &str,
    now: i64,
) -> Result<String, OrchestrationError> {
    let now = store.authorization_now(now);
    let mut current = grant_id.to_owned();
    let mut seen = BTreeSet::new();
    let mut chain: Vec<GrantRow> = Vec::new();
    for _ in 0..=MAX_PARENT_DEPTH {
        if !seen.insert(current.clone()) {
            return Err(denied());
        }
        let raw: Option<(
            Option<String>,
            String,
            i64,
            i64,
            Option<i64>,
            String,
            String,
            String,
            bool,
        )> = store
            .conn
            .query_row(
                "SELECT g.parent_grant_id,g.resource_version,g.epoch,g.expires_at,g.revoked_at,
                    g.actions_json,g.labels_json,g.destinations_json,
                    g.dispatch_id IS NOT NULL AND
                        (d.id IS NULL OR d.fenced_at IS NOT NULL OR d.state='fenced'
                         OR (d.state='settled' AND d.outcome IS NOT 'succeeded'))
                 FROM grants g LEFT JOIN dispatches d ON d.id=g.dispatch_id AND d.grant_set_id=g.id
                 WHERE g.id=?1 AND g.run_id=?2",
                params![current, run_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("resolve grant ancestry", e))?;
        let (parent, version, epoch, expires_at, revoked, actions, labels, destinations, fenced) =
            raw.ok_or_else(denied)?;
        if revoked.is_some() || fenced || expires_at <= now || version.is_empty() || epoch <= 0 {
            return Err(denied());
        }
        let parse = |raw: &str| serde_json::from_str::<BTreeSet<String>>(raw).map_err(|_| denied());
        let row = GrantRow {
            id: current,
            parent,
            version,
            epoch,
            expires_at,
            actions: parse(&actions)?,
            labels: parse(&labels)?,
            destinations: parse(&destinations)?,
        };
        if let Some(child) = chain.last() {
            if child.version != row.version
                || child.epoch != row.epoch
                || child.expires_at > row.expires_at
                || !child.actions.is_subset(&row.actions)
                || !child.labels.is_subset(&row.labels)
                || !child.destinations.is_subset(&row.destinations)
                || !row.actions.contains("delegate.task")
                || !row.labels.contains("internal")
                || !row.destinations.contains("local:workspace")
            {
                return Err(denied());
            }
        }
        let next = row.parent.clone();
        chain.push(row);
        match next {
            Some(parent) => current = parent,
            None => {
                let encoded = serde_json::to_vec(&chain).map_err(|_| denied())?;
                return Ok(hex::encode(Sha256::digest(encoded)));
            }
        }
    }
    Err(denied())
}

/// Fence all delegated tasks whose authorization depends on a revoked attempt,
/// including queued descendants of a normally settled intermediate parent.
/// UNION (rather than UNION ALL) also terminates on corrupt cyclic data.
pub(super) fn revoke_dispatch_lineage(
    store: &mut OrchestrationStore,
    dispatch_id: &str,
    now: i64,
) -> Result<(), OrchestrationError> {
    let affected = store
        .conn
        .prepare(
            "WITH RECURSIVE lineage(id,run_id) AS (
            SELECT id,run_id FROM grants WHERE dispatch_id=?1
            UNION SELECT g.id,g.run_id FROM grants g JOIN lineage l
              ON g.parent_grant_id=l.id AND g.run_id=l.run_id
         )
         SELECT DISTINCT t.id FROM tasks t
         WHERE t.state NOT IN ('completed','cancelled','failed','circuit_broken')
           AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.id=?1 AND d.task_id=t.id)
           AND (EXISTS(SELECT 1 FROM delegated_tasks dt JOIN lineage l ON dt.grant_id=l.id
                      WHERE dt.task_id=t.id AND l.run_id=t.run_id)
                OR EXISTS(SELECT 1 FROM dispatches d JOIN lineage l ON d.grant_set_id=l.id
                          WHERE d.id=t.active_dispatch_id AND l.run_id=t.run_id))",
        )
        .and_then(|mut s| {
            s.query_map([dispatch_id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|e| store_err("resolve revoked delegation descendants", e))?;
    store
        .conn
        .execute(
            "WITH RECURSIVE lineage(id,run_id) AS (
            SELECT id,run_id FROM grants WHERE dispatch_id=?1
            UNION SELECT g.id,g.run_id FROM grants g JOIN lineage l
              ON g.parent_grant_id=l.id AND g.run_id=l.run_id
         )
         UPDATE grants SET revoked_at=COALESCE(revoked_at,?2)
         WHERE id IN (SELECT id FROM lineage)",
            params![dispatch_id, now],
        )
        .map_err(|e| store_err("revoke dispatch grant lineage", e))?;
    for task_id in affected {
        store.cancel_single_task(&task_id, now)?;
    }
    Ok(())
}

pub(super) fn dispatch_binding(
    store: &OrchestrationStore,
    run_id: &str,
    dispatch: &str,
    now: i64,
) -> Result<String, OrchestrationError> {
    let id: String = store.conn.query_row(
        "SELECT d.grant_set_id FROM dispatches d JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
         WHERE d.id=?1 AND g.run_id=?2",
        params![dispatch,run_id], |r|r.get(0),
    ).optional().map_err(|e|store_err("resolve dispatch grant identity",e))?.ok_or_else(denied)?;
    live_binding(store, run_id, &id, now)
}

pub(super) fn pending_delegation_valid(
    store: &OrchestrationStore,
    run_id: &str,
    task: &str,
    now: i64,
) -> Result<bool, OrchestrationError> {
    let now = store.authorization_now(now);
    let parent: Option<(String, bool)> = store
        .conn
        .query_row(
            "SELECT dt.grant_id, EXISTS(SELECT 1 FROM delegation_ceiling c
              WHERE c.task_id=dt.task_id AND c.grant_id=dt.grant_id AND c.expires_at>?2)
             FROM delegated_tasks dt WHERE dt.task_id=?1",
            params![task, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("resolve queued delegation", e))?;
    match parent {
        None => Ok(true),
        Some((_, false)) => Ok(false),
        Some((id, true)) => still_live(live_binding(store, run_id, &id, now)),
    }
}

pub(super) fn still_live(
    binding: Result<String, OrchestrationError>,
) -> Result<bool, OrchestrationError> {
    match binding {
        Ok(_) => Ok(true),
        Err(err) if err.code == ErrorCode::Unauthorized => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_lineage_denies_revoked_ancestor_and_scope_expansion() {
        let store = OrchestrationStore::open_in_memory("g").unwrap();
        store.conn.execute_batch(r#"
            INSERT INTO grants(id,run_id,parent_grant_id,resource_version,actions_json,labels_json,destinations_json,epoch,expires_at,created_at) VALUES
                ('parent','r',NULL,'v1','["delegate.task","workspace.read"]','["internal"]','["local:workspace"]',1,9000,1),
                ('middle','r','parent','v1','["delegate.task","workspace.read"]','["internal"]','["local:workspace"]',1,8000,1),
                ('leaf','r','middle','v1','["workspace.read"]','["internal"]','["local:workspace"]',1,7000,1);
        "#).unwrap();
        let binding = live_binding(&store, "r", "leaf", 1000).unwrap();
        store
            .conn
            .execute("UPDATE grants SET expires_at=8500 WHERE id='parent'", [])
            .unwrap();
        assert_ne!(binding, live_binding(&store, "r", "leaf", 1000).unwrap());
        store
            .conn
            .execute("UPDATE grants SET revoked_at=1001 WHERE id='parent'", [])
            .unwrap();
        assert_eq!(
            live_binding(&store, "r", "leaf", 1002).unwrap_err().code,
            ErrorCode::Unauthorized
        );
        store.conn.execute("UPDATE grants SET revoked_at=NULL,actions_json='[\"delegate.task\"]' WHERE id='parent'", []).unwrap();
        assert!(live_binding(&store, "r", "leaf", 1002).is_err());
        store.conn.execute("UPDATE grants SET actions_json='[\"delegate.task\",\"workspace.read\"]',parent_grant_id='leaf' WHERE id='parent'", []).unwrap();
        assert!(live_binding(&store, "r", "leaf", 1002).is_err());
    }

    #[test]
    fn revoked_grant_ancestor_blocks_queued_descendant_without_starving_another_task() {
        use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
        use serde_json::json;

        let mut store = OrchestrationStore::open_in_memory("g").unwrap();
        let (run, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "Delegation lineage".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1000,
            )
            .unwrap();
        let create = |store: &mut OrchestrationStore,
                      title: &str,
                      parent: Option<String>,
                      actions: &[&str]| {
            store
                .create_task(
                    &CreateTaskParams {
                        run_id: run.clone(),
                        title: title.into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: parent,
                        depends_on: vec![],
                        spec: json!({}),
                        requested_scope: actions.iter().map(|a| (*a).to_owned()).collect(),
                        branch: None,
                    },
                    1001,
                )
                .unwrap()
                .0
        };
        let grant_id = |store: &OrchestrationStore, dispatch: &str| -> String {
            store
                .conn
                .query_row(
                    "SELECT grant_set_id FROM dispatches WHERE id=?1",
                    [dispatch],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let root = create(
            &mut store,
            "root",
            None,
            &["delegate.task", "workspace.read"],
        );
        let root_claim = store.claim_next(1010).unwrap().unwrap();
        assert_eq!(root_claim.task_id, root);
        store
            .mark_dispatch_active(&root_claim.dispatch_id, 1011)
            .unwrap();
        let root_grant = grant_id(&store, &root_claim.dispatch_id);
        let middle = create(
            &mut store,
            "middle",
            Some(root),
            &["delegate.task", "workspace.read"],
        );
        store
            .conn
            .execute(
                "INSERT INTO delegated_tasks(task_id,grant_id) VALUES(?1,?2)",
                params![middle, root_grant],
            )
            .unwrap();
        let middle_claim = store.claim_next(1020).unwrap().unwrap();
        assert_eq!(middle_claim.task_id, middle);
        store
            .mark_dispatch_active(&middle_claim.dispatch_id, 1021)
            .unwrap();
        let middle_grant = grant_id(&store, &middle_claim.dispatch_id);
        let leaf = create(&mut store, "leaf", Some(middle), &["workspace.read"]);
        store
            .conn
            .execute(
                "INSERT INTO delegated_tasks(task_id,grant_id) VALUES(?1,?2)",
                params![leaf, middle_grant],
            )
            .unwrap();
        // The immediate parent is still valid; the root is no longer valid.
        store
            .conn
            .execute(
                "UPDATE grants SET revoked_at=1030 WHERE id=?1",
                [&root_grant],
            )
            .unwrap();
        let other = create(&mut store, "unrelated", None, &[]);
        let next = store.claim_next(1040).unwrap().unwrap();
        assert_eq!(next.task_id, other);
        assert_eq!(
            store
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM dispatches WHERE task_id=?1",
                    [&leaf],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        assert_eq!(
            store
                .conn
                .query_row("SELECT state FROM tasks WHERE id=?1", [&leaf], |r| r
                    .get::<_, String>(0))
                .unwrap(),
            "ready"
        );
    }

    #[test]
    fn abandonment_cancels_running_and_queued_descendants_but_preserves_normal_async_delegation() {
        use crate::orchestration::contract::{
            CreateRunParams, CreateTaskParams, WorkerDoneParams, WorkerOutcome,
        };
        use serde_json::json;
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let (run, _) = s
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "lineage fence".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1000,
            )
            .unwrap();
        let make = |s: &mut OrchestrationStore, title: &str, parent: Option<String>| {
            s.create_task(
                &CreateTaskParams {
                    run_id: run.clone(),
                    title: title.into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: parent,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["delegate.task".into(), "workspace.read".into()],
                    branch: None,
                },
                1001,
            )
            .unwrap()
            .0
        };
        let claim = |s: &mut OrchestrationStore, at: i64| {
            let c = s.claim_next(at).unwrap().unwrap();
            s.mark_dispatch_active(&c.dispatch_id, at + 1).unwrap();
            c
        };
        let grant = |s: &OrchestrationStore, id: &str| {
            s.conn
                .query_row(
                    "SELECT grant_set_id FROM dispatches WHERE id=?1",
                    [id],
                    |r| r.get::<_, String>(0),
                )
                .unwrap()
        };
        let bind = |s: &OrchestrationStore, task: &str, g: &str| {
            s.conn
                .execute(
                    "INSERT INTO delegated_tasks(task_id,grant_id) VALUES(?1,?2)",
                    params![task, g],
                )
                .unwrap();
        };
        let root = make(&mut s, "root", None);
        let parent = claim(&mut s, 1010);
        let root_grant = grant(&s, &parent.dispatch_id);
        let child = make(&mut s, "child", Some(root.clone()));
        bind(&s, &child, &root_grant);
        let running = claim(&mut s, 1020);
        assert_eq!(running.task_id, child);
        let child_grant = grant(&s, &running.dispatch_id);
        let leaf = make(&mut s, "leaf", Some(child));
        bind(&s, &leaf, &child_grant);
        // Normal completion of the intermediate task must preserve its
        // already-authorized asynchronous child's eligibility.
        let revision = s
            .conn
            .query_row(
                "SELECT revision FROM tasks WHERE id=?1",
                [&running.task_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        s.worker_done(
            &WorkerDoneParams {
                dispatch_id: running.dispatch_id.clone(),
                task_id: running.task_id.clone(),
                revision: revision.to_string(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec![],
            },
            1022,
        )
        .unwrap();
        s.confirm_stop(&running.dispatch_id, 1023).unwrap();
        assert!(pending_delegation_valid(&s, &run, &leaf, 1030).unwrap());
        let leaf_claim = claim(&mut s, 1030);
        let leaf_grant = grant(&s, &leaf_claim.dispatch_id);
        let queued = make(&mut s, "queued", Some(leaf));
        bind(&s, &queued, &leaf_grant);
        s.abandon_dispatch(&parent.dispatch_id, 1040).unwrap();
        assert!(live_binding(&s, &run, &root_grant, 1041).is_err());
        assert!(live_binding(&s, &run, &leaf_grant, 1041).is_err());
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [&leaf_claim.dispatch_id],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "stopping"
        );
        assert_eq!(
            s.conn
                .query_row("SELECT state FROM tasks WHERE id=?1", [&queued], |r| r
                    .get::<_, String>(
                    0
                ))
                .unwrap(),
            "cancelled"
        );
        assert_eq!(
            s.active_slot_count().unwrap(),
            2,
            "unverified and stopping slots remain held"
        );
        let other = make(&mut s, "unrelated", None);
        assert_eq!(s.claim_next(1050).unwrap().unwrap().task_id, other);
    }
}
