use super::*;
use crate::orchestration::{
    billing_admission,
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, OrchestrationResponse},
    service::OrchestrationService,
    store::now_ms,
};

fn call(
    owner: &OrchestrationService,
    window: &str,
    command: &str,
    p: Value,
) -> OrchestrationResponse {
    owner.execute(
        &AuthenticatedPrincipal::desktop_human(window, now_ms()),
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            command: command.into(),
            params: p,
        },
    )
}

fn proposal() -> Value {
    json!({
        "projectId":"repo","leadAgent":"Codex","objective":"review","baseRef":"main",
        "requestedScope":["worktree:read","delegate.task"],"delegateBudget":{"turnNano":"80","limitNano":"200"}
    })
}

fn stage(owner: &OrchestrationService) -> (String, Value) {
    let response = call(owner, "main", "run.plan", proposal());
    assert!(response.ok, "{:?}", response.error);
    let result = response.result.unwrap();
    let view = owner.subscribe("main").unwrap();
    assert_eq!(view.tasks.as_array().unwrap().len(), 1);
    let task = &view.tasks[0];
    assert_eq!(task["planOnly"], true);
    assert_eq!(task["id"], result["taskId"]);
    assert_eq!(task["requestedScope"], proposal()["requestedScope"]);
    assert_eq!(task["delegatePlan"]["budget"], proposal()["delegateBudget"]);
    let review = &task["delegatePlan"]["review"];
    assert_eq!(review.as_str().unwrap().len(), 64);
    assert!(
        owner.subscribe("detached").unwrap().tasks[0]
            .get("delegatePlan")
            .is_none()
    );
    let approval = json!({"runId":task["runId"],"decision":"approve",
        "approvedScope":proposal()["requestedScope"],"expectedProjectId":"repo","expectedBaseRef":"main",
        "delegateReview":review});
    (task["id"].as_str().unwrap().into(), approval)
}

#[test]
fn r127_invalid_mixed_or_unfunded_delegation_is_not_scheduled() {
    let root = tempfile::tempdir().unwrap();
    let owner = OrchestrationService::open_persistent(root.path(), "g").unwrap();
    assert!(!call(&owner, "detached", "run.plan", proposal()).ok);
    for change in [
        json!({"leadAgent":"Taomni Built-in"}),
        json!({"leadAgent":"acp-v2-preview"}),
        json!({"leadAgent":"other"}),
        json!({"leadAgent":"acp-v2"}),
        json!({"requestedScope":["worktree:read","worktree:write","delegate.task"]}),
        json!({"requestedScope":["worktree:read","delegate.task","document.edit"]}),
        json!({"requestedScope":["worktree:read","delegate.task","model.request"]}),
        json!({"requestedScope":["worktree:read"]}),
        json!({"delegateBudget":null}),
        json!({"delegateBudget":{"turnNano":"80","limitNano":"159"}}),
        json!({"delegateBudget":{"turnNano":"080","limitNano":"200"}}),
        json!({"delegateBudget":{"turnNano":"1","limitNano":"1000000000000000000"}}),
        json!({"delegateBudget":{"turnNano":1,"limitNano":"2"}}),
        json!({"delegateBudget":{"turnNano":"1","limitNano":"2","turnMode":"strict"}}),
    ] {
        let mut p = proposal();
        p.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        assert!(!call(&owner, "main", "run.plan", p).ok, "{change}");
    }
    let mut no = proposal();
    no.as_object_mut().unwrap().remove("delegateBudget");
    assert!(!call(&owner, "main", "run.plan", no).ok);
    assert_eq!(owner.subscribe("main").unwrap().runs, json!([]));
}

#[test]
fn r127_explicit_owner_decision_binds_both_amounts_and_backup_clears_it() {
    let root = tempfile::tempdir().unwrap();
    let owner = OrchestrationService::open_persistent(root.path(), "g").unwrap();
    let (task, approval) = stage(&owner);
    assert!(!call(&owner, "detached", "run.approve", approval.clone()).ok);
    for key in ["delegateReview", "approvedScope"] {
        let mut missing = approval.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(!call(&owner, "main", "run.approve", missing).ok);
    }
    let mut stale = approval.clone();
    stale["delegateReview"] = json!("f".repeat(64));
    assert!(!call(&owner, "main", "run.approve", stale).ok);
    assert!(
        !owner
            .commit(|s| Ok(billing_admission::claim(s, true, now_ms())?.is_some()))
            .unwrap()
    );
    let result = call(&owner, "main", "run.approve", approval);
    assert!(result.ok, "{:?}", result.error);
    let mut store = owner.store_guard().unwrap();
    assert!(check(&store, &task, true).is_ok());
    assert!(check(&store, &task, false).is_err());
    let backup = root.path().join("archive.db");
    store.backup_to_path(&backup).unwrap();
    assert!(
        check(
            &OrchestrationStore::open(&backup, "g").unwrap(),
            &task,
            true
        )
        .is_err()
    );
    let (claim, _) = billing_admission::claim(&mut store, true, now_ms())
        .unwrap()
        .unwrap();
    assert_eq!(claim.task_id, task);
    assert_eq!(
        store
            .query_budget_status(&format!("run:{}", claim.run_id))
            .unwrap()
            .reserved_nano,
        "80"
    );
    store
        .mark_dispatch_active(&claim.dispatch_id, now_ms())
        .unwrap();
    let mut actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    actor.audience = "cli".into();
    for cmd in [
        "task.create",
        "worker.stop",
        "worker.abandon",
        "question.answer",
        "domain.execute",
    ] {
        assert!(authorize_coordinator(&store, &task, &actor, cmd).is_err());
    }
    assert!(authorize_coordinator(&store, &task, &actor, "worker.done").is_ok());
    actor.audience = AUDIENCE.into();
    assert!(authorize_coordinator(&store, &task, &actor, "domain.execute").is_ok());
    store
        .conn
        .execute(
            "UPDATE tasks SET spec_json=json_set(spec_json,'$.estimatedTurnNano','81')",
            [],
        )
        .unwrap();
    assert!(check(&store, &task, true).is_err());
}

#[test]
fn r127_changed_run_policy_invalidates_review_but_never_prevents_cancellation() {
    let root = tempfile::tempdir().unwrap();
    let owner = OrchestrationService::open_persistent(root.path(), "g").unwrap();
    let (_, approval) = stage(&owner);
    let run = approval["runId"].as_str().unwrap();
    owner
        .commit(|s| s.set_budget_policy(&format!("run:{run}"), 300, None, now_ms()))
        .unwrap();
    assert!(!call(&owner, "main", "run.approve", approval.clone()).ok);
    let view = owner.subscribe("main").unwrap();
    assert!(view.tasks[0].get("delegatePlan").is_none());
    assert!(
        call(
            &owner,
            "main",
            "run.approve",
            json!({"runId":run,"decision":"cancel"})
        )
        .ok
    );
    assert_eq!(
        owner.subscribe("main").unwrap().tasks[0]["state"],
        "cancelled"
    );
}

#[path = "delegate_subplan_tests.rs"]
mod subplan_tests;

#[path = "delegate_status_tests.rs"]
mod status;
