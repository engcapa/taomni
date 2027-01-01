//! In-memory rows for the local registration projection. No checkout,
//! remote host, credentials, or provider is needed.
use super::*;
use crate::orchestration::store::schema::initialize_connection;
use rusqlite::params;

fn seeded() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    initialize_connection(&c).unwrap();
    c.execute("INSERT INTO runs(id, project_id,base_ref,objective, coordinator_principal,
        lead_agent,policy_version,state,created_at,pinned_repo_root,pinned_base_commit)
        VALUES ('r','project','main','Review','desktop-human','Codex','1','active',1,'/private/source',?1)",
        ["a".repeat(40)]).unwrap();
    c.execute_batch("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES ('t','r','task','Codex','main','{}','[]','completed',1,2),
               ('child','r','other','Codex','main','{}','[]','completed',1,2);
        UPDATE tasks SET parent_task_id='t' WHERE id='child';").unwrap();
    c
}

fn attempt(c: &Connection, i: i64) -> String {
    let dispatch = format!("disp-{i:032x}");
    let id = format!("wt-{dispatch}");
    c.execute(
        "INSERT INTO dispatches(id, task_id,attempt_seq,agent_id,environment_id,
        worktree_id,grant_set_id,state,created_at)
        VALUES (?1,'t',?2,'Codex','local','wt-reserved','test','completed',1)",
        params![dispatch, i],
    )
    .unwrap();
    c.execute(
        "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,
        base_commit,owner_dispatch_id,created_at)
        VALUES (?1,'r','t','/private/source',?2,'private-branch',?3,?4,?5)",
        params![id, format!("/private/{i}"), "a".repeat(40), dispatch, i],
    )
    .unwrap();
    id
}

fn registration(c: &Connection, repo: &str, number: i64) -> String {
    let key = format!("{repo}#{number}");
    c.execute("INSERT INTO pr_watches(pr_key,run_id,task_id,host,repo_id,pr_number,head_oid,base_ref,updated_at_ms)
        VALUES(?1,'r','t','github.com',?2,?3,?4,'private-branch',?3)",
        params![key,repo,number,"c".repeat(40)]).unwrap();
    key
}

fn links(c: &Connection) -> Value {
    let mut tasks = json!([{"id":"t","runId":"r"},{"id":"child","runId":"r"},{"id":"t","runId":"another","feedLinks":{"stale":true}}]);
    project(c, &mut tasks).unwrap();
    assert!(tasks[1].get("feedLinks").is_none());
    assert!(tasks[2].get("feedLinks").is_none());
    tasks[0]["feedLinks"].take()
}

#[test]
fn r2536_only_registered_keys_leave_storage() {
    let c = seeded();
    let wt = attempt(&c, 1);
    let pr = registration(&c, "Mixed.Case/task-report", 9_999_999_999);
    let expected = json!({"worktrees":[wt],"pullRequests":[pr],"moreWorktrees":false,"morePullRequests":false});
    assert_eq!(links(&c), expected);
    c.execute_batch("UPDATE runs SET state='settled'; UPDATE pr_watches SET terminated=1;")
        .unwrap();
    assert_eq!(links(&c), expected);
    c.execute_batch("DELETE FROM worktrees; DELETE FROM pr_watches;")
        .unwrap();
    assert!(links(&c).is_null());
}

#[test]
fn r2537_registration_must_match_the_local_attempt_and_pin() {
    for sql in [
        "UPDATE worktrees SET quarantined=1",
        "UPDATE worktrees SET owner_dispatch_id=NULL",
        "UPDATE worktrees SET run_id='another'",
        "UPDATE worktrees SET task_id='child'",
        "UPDATE worktrees SET id='wt-reserved'",
        "UPDATE worktrees SET repo_root='/other'",
        "UPDATE worktrees SET base_commit='other'",
        "UPDATE worktrees SET created_at=0",
        "UPDATE dispatches SET environment_id='remote'",
        "UPDATE dispatches SET task_id='child'",
        "UPDATE runs SET state='archived'",
        "UPDATE runs SET coordinator_principal='other'",
    ] {
        let c = seeded();
        attempt(&c, 1);
        c.execute_batch(sql).unwrap();
        assert!(links(&c).is_null(), "{sql}");
    }
    assert!(!worktree("wt-disp-0123456789abcdef0123456789abcdeF"));
}

#[test]
fn r2538_watch_keys_require_a_canonical_parent_binding() {
    for sql in [
        "UPDATE pr_watches SET task_id='child'",
        "UPDATE pr_watches SET run_id='another'",
        "UPDATE pr_watches SET host='example.invalid'",
        "UPDATE pr_watches SET head_oid='missing'",
        "UPDATE pr_watches SET pr_key='org/project#01'",
        "UPDATE pr_watches SET repo_id='Org/project'",
        "UPDATE runs SET pinned_repo_root=NULL",
        "UPDATE runs SET coordinator_principal='other'",
    ] {
        let c = seeded();
        registration(&c, "org/project", 1);
        c.execute_batch(sql).unwrap();
        assert!(links(&c).is_null(), "{sql}");
    }
    let c = seeded();
    for repo in [
        "org/..",
        "./project",
        "org/sub/path",
        "org/a b",
        "org/GhP_example",
        "org/sk-1234567890123456",
    ] {
        registration(&c, repo, 1);
    }
    registration(&c, "org/project", 0);
    registration(&c, "org/project", 10_000_000_000);
    assert!(links(&c).is_null());
}

#[test]
fn r2539_only_valid_distinct_rows_count_towards_each_limit() {
    let c = seeded();
    for n in 1..=16 {
        attempt(&c, n);
        registration(&c, "o/r", n);
    }
    registration(&c, "o/..", 30);
    let first = links(&c);
    assert_eq!(first["morePullRequests"], false);
    assert_eq!(first["moreWorktrees"], false);
    let id = attempt(&c, 17);
    let next = links(&c);
    assert_eq!(next["moreWorktrees"], true);
    assert_eq!(next["morePullRequests"], false);
    assert_eq!(next["worktrees"][0], id);
    assert_eq!(next["worktrees"].as_array().unwrap().len(), 16);
    registration(&c, "o/r", 17);
    let last = links(&c);
    assert_eq!(last["morePullRequests"], true);
    assert_eq!(last["pullRequests"][15], "o/r#2");
    assert_eq!(last["pullRequests"].as_array().unwrap().len(), 16);
}

#[test]
fn r2540_only_private_snapshots_offer_registration_filters() {
    use crate::orchestration::service::OrchestrationService;
    let svc = OrchestrationService::open_in_memory("links").unwrap();
    let store = svc.store_guard().unwrap();
    for (label, private, allowed) in [
        ("main", true, true),
        ("main", false, false),
        ("other", true, false),
    ] {
        let snap = store
            .build_snapshot_for_window("sub".into(), label, private)
            .unwrap();
        assert_eq!(snap.capabilities.iter().any(|v| v == "feed.links"), allowed);
    }
}
