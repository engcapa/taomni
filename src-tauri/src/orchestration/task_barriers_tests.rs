use super::*;
use crate::orchestration::store::schema::initialize_connection;
use rusqlite::params;
use serde_json::json;

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    initialize_connection(&db).unwrap();
    db.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,
             policy_version,state,created_at)
         VALUES('r','p','main','verify','desktop-human','Codex','1','active',1),
               ('other','p','main','elsewhere','desktop-human','Codex','1','active',1);",
    )
    .unwrap();
    db
}

fn task(id: &str, state: &str, deps: &[&str]) -> Value {
    json!({"id":id,"runId":"r","state":state,"dependsOn":deps})
}

fn gate(db: &Connection, target: &str, state: &str, expires: Option<i64>) {
    db.execute(
        "INSERT INTO gates(id,run_id,target_id,state,created_at,expires_at,reason,principal_ref)
         VALUES('private-gate-'||(SELECT count(*) FROM gates),'r',?1,?2,1,?3,'hidden','operator')",
        params![target, state, expires],
    )
    .unwrap();
}

#[test]
fn r2596_only_direct_unfinished_predecessors_hold_each_waiting_task_once() {
    let db = db();
    let mut tasks = json!([
        task("a", "running", &[]),
        task("b", "pending", &["a"]),
        task("c", "pending", &["b"]),
        task("failed", "failed", &[]),
        task("cancelled", "cancelled", &[]),
        task("circuit", "circuit_broken", &[]),
        task("done", "completed", &[]),
        task(
            "join",
            "blocked_dependency",
            &["a", "a", "failed", "cancelled", "circuit", "done"]
        ),
        task("retired", "cancelled", &["a"]),
        task("child", "waiting_input", &[])
    ]);
    tasks[9]["parentTaskId"] = json!("a");
    project(&db, &mut tasks, 100);
    assert_eq!(tasks[0]["flow"]["blockedDownstream"], 2);
    assert_eq!(tasks[1]["flow"]["blockedDownstream"], 1);
    assert_eq!(tasks[1]["flow"]["waitingOn"], 1);
    assert_eq!(tasks[2]["flow"]["blockedDownstream"], 0);
    for i in 3..=5 {
        assert_eq!(tasks[i]["flow"]["blockedDownstream"], 1);
    }
    assert_eq!(tasks[6]["flow"]["blockedDownstream"], 0);
    assert_eq!(tasks[7]["flow"]["waitingOn"], 4);
    assert_eq!(tasks[7]["flow"]["failedDependencies"], 3);
    assert_eq!(tasks[8]["flow"]["waitingOn"], 0);
}

#[test]
fn r2597_retry_and_completion_refresh_both_ends_without_promoting_the_task() {
    let db = db();
    let mut tasks = json!([
        task("a", "failed", &[]),
        task("b", "blocked_dependency", &["a"]),
        task("c", "pending", &["a", "b"])
    ]);
    project(&db, &mut tasks, 100);
    assert_eq!(tasks[1]["flow"]["failedDependencies"], 1);
    assert_eq!(tasks[2]["flow"]["waitingOn"], 2);
    tasks[0]["state"] = json!("running");
    project(&db, &mut tasks, 101);
    assert_eq!(tasks[1]["flow"]["failedDependencies"], 0);
    assert_eq!(tasks[1]["flow"]["waitingOn"], 1);
    tasks[0]["state"] = json!("completed");
    tasks[1]["state"] = json!("ready");
    project(&db, &mut tasks, 102);
    assert_eq!(tasks[0]["flow"]["blockedDownstream"], 0);
    assert_eq!(tasks[1]["flow"]["waitingOn"], 0);
    assert_eq!(tasks[1]["flow"]["blockedDownstream"], 1);
    assert_eq!(tasks[2]["flow"]["waitingOn"], 1);
    assert_eq!(tasks[2]["state"], "pending");
    assert_eq!(tasks[2]["dependsOn"], json!(["a", "b"]));
}

#[test]
fn r2598_gate_deadlines_use_snapshot_time_without_disclosing_or_deciding() {
    let db = db();
    for (state, expires) in [
        ("open", None),
        ("open", Some(99)),
        ("open", Some(100)),
        ("open", Some(101)),
        ("approved", Some(90)),
        ("denied", None),
        ("expired", None),
    ] {
        gate(&db, "running", state, expires);
    }
    let mut tasks = json!([task("running", "running", &[]), task("ready", "ready", &[])]);
    project(&db, &mut tasks, 100);
    assert_eq!(
        tasks[0]["flow"],
        json!({
            "blockedDownstream":0,"waitingOn":0,"failedDependencies":0,
            "gates":{"open":2,"denied":1,"expired":3,"approved":1}
        })
    );
    assert_eq!(tasks[0]["state"], "running");
    assert_eq!(
        tasks[1]["flow"]["gates"],
        json!({"open":0,"denied":0,"expired":0,"approved":0})
    );
    project(&db, &mut tasks, 101);
    assert_eq!(tasks[0]["flow"]["gates"]["open"], 1);
    assert_eq!(tasks[0]["flow"]["gates"]["expired"], 4);
    let undecided: i64 = db
        .query_row(
            "SELECT count(*) FROM gates WHERE state='open' AND version=1
                   AND decision IS NULL AND resolved_at IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(undecided, 4);
}

#[test]
fn r2599_ambiguous_edges_and_conflicting_gate_targets_never_look_clear() {
    let db = db();
    let mut tasks = json!([
        task("a", "ready", &[]),
        task("b", "pending", &["a"]),
        task("c", "pending", &["a"]),
        task("d", "ready", &[]),
        task("e", "ready", &[]),
        task("f", "ready", &[]),
        task("other", "ready", &[]),
    ]);
    project(&db, &mut tasks, 100);
    assert_eq!(tasks[0]["flow"]["blockedDownstream"], 2);
    tasks[1]["runId"] = json!("other");
    tasks[2]["dependsOn"] = json!(["missing"]);
    gate(&db, "d", "approved", None);
    gate(&db, "d", "open", None);
    gate(&db, "e", "unsupported", None);
    gate(&db, "f", "open", None);
    db.execute_batch(
        "UPDATE gates SET run_id='other' WHERE target_id='d' AND state='open';
         UPDATE gates SET expires_at='unknown' WHERE target_id='f';",
    )
    .unwrap();
    project(&db, &mut tasks, 101);
    for i in 0..=5 {
        assert!(tasks[i].get("flow").is_none(), "{i}");
    }
    assert_eq!(tasks[6]["flow"]["waitingOn"], 0);
    db.execute_batch("DROP TABLE gates").unwrap();
    project(&db, &mut tasks, 102);
    assert!(tasks[6].get("flow").is_none());
}

#[test]
fn r2600_private_snapshot_explains_claim_barriers_without_changing_other_audiences() {
    use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
    use crate::orchestration::store::OrchestrationStore;
    let mut store = OrchestrationStore::open_in_memory("flow").unwrap();
    let (run, _) = store
        .create_run(
            "desktop-human",
            &CreateRunParams {
                project_id: "project".into(),
                base_ref: "main".into(),
                objective: "review".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1,
        )
        .unwrap();
    let create = |title: &str, depends_on| CreateTaskParams {
        run_id: run.clone(),
        title: title.into(),
        agent_id: "Claude Code".into(),
        parent_task_id: None,
        depends_on,
        spec: json!({}),
        requested_scope: vec!["worktree:read".into()],
        branch: None,
    };
    let (first, _, _) = store.create_task(&create("first", vec![]), 2).unwrap();
    store
        .create_task(&create("second", vec![first.clone()]), 3)
        .unwrap();
    let (gate, _) = store.create_gate(&run, &first, None, 4).unwrap();
    let plain = store.list_tasks_json(None).unwrap();
    for (label, private, visible) in [
        ("main", true, true),
        ("main", false, false),
        ("detached", true, false),
    ] {
        let tasks = store
            .build_snapshot_for_window("s".into(), label, private)
            .unwrap()
            .tasks;
        let first = tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == first)
            .unwrap();
        assert_eq!(first.get("flow").is_some(), visible);
        if visible {
            assert_eq!(first["flow"]["blockedDownstream"], 1);
            assert_eq!(first["flow"]["gates"]["open"], 1);
        }
    }
    assert_eq!(store.list_tasks_json(None).unwrap(), plain);
    assert!(
        plain
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("flow").is_none())
    );
    assert!(store.claim_next(5).unwrap().is_none());
    store
        .resolve_gate(&gate, 1, "allow", "desktop-human", None, 6)
        .unwrap();
    let tasks = store
        .build_snapshot_for_window("s".into(), "main", true)
        .unwrap()
        .tasks;
    let approved = tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == first)
        .unwrap();
    assert_eq!(approved["flow"]["gates"]["open"], 0);
    assert_eq!(approved["flow"]["gates"]["approved"], 1);
    assert_eq!(store.claim_next(7).unwrap().unwrap().task_id, first);
    assert!(store.claim_next(8).unwrap().is_none());
}
