use super::*;
use crate::orchestration::contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole};

fn fixture() -> OrchestrationStore {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    seed(&store);
    store
}

fn seed(store: &OrchestrationStore) {
    store.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
         VALUES('r','project','main','task gate','human','Codex','v1','active',1);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
         VALUES('t','r','test','Codex','main','{}','[\"worktree:read\"]','ready',2,2);",
    ).unwrap();
}

fn offer(store: &OrchestrationStore) -> Value {
    let revision: i64 = store
        .conn
        .query_row("SELECT revision FROM tasks WHERE id='t'", [], |r| r.get(0))
        .unwrap();
    let mut tasks = json!([{"id":"t","runId":"r","revision":revision.to_string()}]);
    project(store, &mut tasks, "inst-review", 4).unwrap();
    tasks[0]["dispatchGate"].clone()
}

fn create(expected: &Value) -> OrchestrationRequest {
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        command: "gate.create".into(),
        request_id: "pause".into(),
        params: json!({"expected":expected}),
    }
}

fn allow(expected: &Value) -> OrchestrationRequest {
    OrchestrationRequest {
        command: "gate.resolve".into(),
        request_id: "allow".into(),
        params: json!({"expected":expected,"gateId":expected["gateId"],"revision":expected["revision"],"decision":"allow"}),
        ..create(expected)
    }
}

fn owner() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", 3)
}

fn apply(store: &mut OrchestrationStore, req: &OrchestrationRequest) -> Result<Reply> {
    execute(store, &owner(), req, "inst-review", 4, 10)
}

fn counts(store: &OrchestrationStore) -> (i64, i64, i64) {
    store.conn.query_row(
        "SELECT revision,(SELECT COUNT(*) FROM gates),(SELECT COUNT(*) FROM events WHERE event_type LIKE 'gate.%')
          FROM tasks WHERE id='t'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).unwrap()
}

#[test]
fn r2606_owner_holds_and_releases_the_first_claim_without_replaying_a_review() {
    let mut store = fixture();
    let first = offer(&store);
    assert!(first["gateId"].is_null());
    assert_eq!(first["taskRevision"], "1");
    let create = create(&first);
    let (_, held, _, gate) = apply(&mut store, &create).unwrap();
    assert_eq!(
        held,
        json!({"runId":"r","taskId":"t","gateId":gate,"revision":"1","state":"open"})
    );
    assert!(gate.starts_with(PREFIX));
    assert_eq!(counts(&store), (2, 1, 1));
    assert!(apply(&mut store, &create).is_err());
    let active = offer(&store);
    assert_eq!(active["gateId"], gate);
    let release = allow(&active);
    let (_, receipt, _, id) =
        resolve(&mut store, &owner(), &release, "inst-review", 4, 11).unwrap();
    assert_eq!(id, gate);
    assert_eq!(
        receipt,
        json!({"runId":"r","taskId":"t","gateId":gate,"revision":"2","state":"approved"})
    );
    assert_eq!(counts(&store), (3, 1, 2));
    assert!(apply(&mut store, &release).is_err());
    assert!(apply(&mut store, &create).is_err());
    let next = offer(&store);
    assert_eq!(next["taskRevision"], "3");
    assert!(next["gateId"].is_null());
    assert_eq!(counts(&store), (3, 1, 2));
}

#[test]
fn r2607_never_hold_a_plan_attempt_or_foreign_gate() {
    for sql in [
        "UPDATE tasks SET spec_json='{\"planOnly\":true}'",
        "UPDATE tasks SET spec_json='{\"cancelledBy\":\"owner\"}'",
        "UPDATE tasks SET state='running'",
        "UPDATE tasks SET attempt_count=1",
        "UPDATE runs SET state='settled'",
        "UPDATE tasks SET active_dispatch_id='x'",
        "INSERT INTO gates(id,run_id,target_id,state,created_at) VALUES('ordinary','r','t','open',3)",
        "INSERT INTO gates(id,run_id,target_id,state,created_at) VALUES('other','r','t','denied',3)",
        "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
         VALUES('d','t',1,'Codex','local','w','grant','settled',1)"
    ] {
        let mut store=fixture();
        let old=create(&offer(&store));
        store.conn.execute_batch(sql).unwrap();
        let before=counts(&store);
        assert!(offer(&store).is_null(),"{sql}");
        assert!(apply(&mut store,&old).is_err());
        assert_eq!(before,counts(&store));
    }
}

#[test]
fn r2608_identity_and_epoch_are_checked_before_a_gate_receipt() {
    let mut store = fixture();
    let req = create(&offer(&store));
    apply(&mut store, &req).unwrap();
    let release = allow(&offer(&store));
    let mut wrong_generation = release.clone();
    wrong_generation.params["expected"]["generation"] = json!("previous");
    assert!(apply(&mut store, &wrong_generation).is_err());
    let mut coordinator = owner();
    coordinator.role = PrincipalRole::Coordinator;
    let mut different_device = owner();
    different_device.device_id = Some("different".into());
    let mut legacy = release.clone();
    legacy.params.as_object_mut().unwrap().remove("expected");
    for req in [&req, &release, &legacy] {
        for actor in [
            &coordinator,
            &different_device,
            &AuthenticatedPrincipal::desktop_human("detached", 3),
        ] {
            assert_eq!(
                authorize(&store, actor, req, "inst-review", 4)
                    .unwrap_err()
                    .code,
                ErrorCode::Unauthorized
            );
        }
        assert!(authorize(&store, &owner(), req, "inst-next", 4).is_err());
        assert!(authorize(&store, &owner(), req, "inst-review", 5).is_err());
    }
    assert!(resolve(&mut store, &owner(), &legacy, "inst-review", 4, 12).is_err());
    for (field, bad) in [
        ("gateId", "other"),
        ("decision", "deny"),
        ("revision", "2"),
        ("extra", "write"),
    ] {
        let mut wrong = release.clone();
        wrong.params[field] = json!(bad);
        assert!(apply(&mut store, &wrong).is_err());
    }
    assert_eq!(counts(&store), (2, 1, 1));
}

#[test]
fn r2609_a_dependency_transition_requires_a_new_decision_and_never_unlocks_another_gate() {
    let mut store = fixture();
    store
        .conn
        .execute_batch("UPDATE tasks SET state='pending'")
        .unwrap();
    let create = create(&offer(&store));
    apply(&mut store, &create).unwrap();
    let old = allow(&offer(&store));
    store
        .conn
        .execute_batch("UPDATE tasks SET state='blocked_dependency',revision=revision+1")
        .unwrap();
    assert!(apply(&mut store, &old).is_err());
    let current = allow(&offer(&store));
    let (ordinary, _) = store.create_gate("r", "t", None, 4).unwrap();
    assert!(apply(&mut store, &current).is_err());
    assert!(offer(&store).is_null());
    let mut plain = current.clone();
    plain.params = json!({"gateId":ordinary,"revision":"1","decision":"allow"});
    resolve(&mut store, &owner(), &plain, "inst-review", 4, 8).unwrap();
    let fresh = allow(&offer(&store));
    apply(&mut store, &fresh).unwrap();
    let state: String = store
        .conn
        .query_row("SELECT state FROM tasks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(state, "blocked_dependency");
    assert!(offer(&store).is_null());
}

#[test]
fn r2610_event_write_failure_rolls_back_task_revision_and_gate_together() {
    for held in [true, false] {
        let mut store = fixture();
        let mut req = create(&offer(&store));
        if held {
            apply(&mut store, &req).unwrap();
            req = allow(&offer(&store));
        }
        let review = offer(&store);
        let before = counts(&store);
        store.conn.execute_batch("CREATE TRIGGER stop_event BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'full'); END;").unwrap();
        assert!(apply(&mut store, &req).is_err());
        assert_eq!(counts(&store), before);
        assert_eq!(offer(&store), review);
    }
}

#[test]
fn r2610_subscription_and_dispatch_obey_the_same_owner_hold() {
    use crate::orchestration::{service::OrchestrationService, store::now_ms};
    let service = OrchestrationService::open_in_memory("g").unwrap();
    service
        .commit(|s| {
            seed(s);
            Ok(())
        })
        .unwrap();
    let main = service.subscribe("main").unwrap();
    assert!(main.capabilities.iter().any(|c| c == "gate.create"));
    let observer = service.subscribe("observer").unwrap();
    assert!(!observer.capabilities.iter().any(|c| c == "gate.create"));
    assert!(observer.tasks[0]["dispatchGate"].is_null());
    let pause = create(&main.tasks[0]["dispatchGate"]);
    assert!(service.execute(&owner(), pause.clone()).ok);
    let denied = service.execute(
        &AuthenticatedPrincipal::desktop_human("other", 3),
        pause.clone(),
    );
    assert!(denied.result.is_none());
    let replay = service.execute(&owner(), pause);
    assert_eq!(replay.next.as_deref(), Some("idempotent_replay"));
    service
        .commit(|s| {
            assert!(s.claim_next(now_ms())?.is_none());
            Ok(())
        })
        .unwrap();
    let release = allow(&service.subscribe("main").unwrap().tasks[0]["dispatchGate"]);
    service.on_vault_locked(now_ms()).unwrap();
    assert!(service.execute(&owner(), release.clone()).result.is_none());
    service.on_vault_unlocked();
    assert!(service.execute(&owner(), release).result.is_none());
    let mut fresh = allow(&service.subscribe("main").unwrap().tasks[0]["dispatchGate"]);
    fresh.request_id = "verified".into();
    assert!(service.execute(&owner(), fresh).ok);
    service
        .commit(|s| {
            assert_eq!(s.claim_next(now_ms())?.unwrap().task_id, "t");
            assert!(s.claim_next(now_ms())?.is_none());
            Ok(())
        })
        .unwrap();
}
