//! Regressions for actual SQLite writer/command paths (no provider or remote I/O).
use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, WorkerDoneParams, WorkerOutcome,
};
use super::effects::EffectIntent;
use super::scheduler::ClaimedDispatch;
use super::service::OrchestrationService;
use super::store::{OrchestrationStore, now_ms};
use rusqlite::params;
use serde_json::json;
use std::sync::{Arc, Barrier};
use std::time::Duration;

fn claim(s: &mut OrchestrationStore, now: i64) -> ClaimedDispatch {
    claim_scoped(s, now, &["notification.send"])
}

fn claim_scoped(s: &mut OrchestrationStore, now: i64, scope: &[&str]) -> ClaimedDispatch {
    let (run, _) = s
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "p".into(),
                base_ref: "main".into(),
                objective: "regression".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            now,
        )
        .unwrap();
    s.create_task(
        &CreateTaskParams {
            run_id: run,
            title: "test".into(),
            agent_id: "Claude Code".into(),
            parent_task_id: None,
            depends_on: vec![],
            spec: json!({}),
            requested_scope: scope.iter().map(|a| (*a).to_owned()).collect(),
            branch: None,
        },
        now,
    )
    .unwrap();
    let claim = s.claim_next(now).unwrap().unwrap();
    s.mark_dispatch_active(&claim.dispatch_id, now).unwrap();
    claim
}

fn grant(s: &OrchestrationStore, dispatch: &str) -> String {
    s.conn
        .query_row(
            "SELECT grant_set_id FROM dispatches WHERE id=?1",
            [dispatch],
            |r| r.get(0),
        )
        .unwrap()
}

fn delegate(s: &mut OrchestrationStore, root: &ClaimedDispatch, now: i64) -> String {
    let task = s
        .create_task(
            &CreateTaskParams {
                run_id: root.run_id.clone(),
                title: "child".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: Some(root.task_id.clone()),
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["workspace.read".into()],
                branch: None,
            },
            now,
        )
        .unwrap()
        .0;
    s.conn
        .execute(
            "INSERT INTO delegated_tasks(task_id,grant_id) VALUES(?1,?2)",
            params![task, grant(s, &root.dispatch_id)],
        )
        .unwrap();
    task
}

#[test]
fn expired_dispatch_reconciliation_fences_root_and_stops_running_delegation() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let root = claim_scoped(&mut s, 1000, &["delegate.task", "workspace.read"]);
    let child = delegate(&mut s, &root, 1001);
    let c = s.claim_next(1002).unwrap().unwrap();
    assert_eq!(c.task_id, child);
    s.mark_dispatch_active(&c.dispatch_id, 1003).unwrap();
    s.conn
        .execute(
            "UPDATE grants SET expires_at=1100 WHERE id=?1",
            [grant(&s, &root.dispatch_id)],
        )
        .unwrap();
    // Nor is this permitted to continue just because no command is arriving
    // from the provider. This is the same writer operation the supervisor
    // runs before stopping owned actors.
    s.reconcile_invalid_dispatch_authority(1100).unwrap();
    assert_eq!(
        s.conn
            .query_row(
                "SELECT state FROM dispatches WHERE id=?1",
                [&root.dispatch_id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "fenced"
    );
    let child_state: String = s
        .conn
        .query_row(
            "SELECT state FROM dispatches WHERE id=?1",
            [&c.dispatch_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(matches!(child_state.as_str(), "stopping" | "fenced"));
    assert!(super::grant_lineage::dispatch_binding(&s, &c.run_id, &c.dispatch_id, 1100).is_err());
}

#[test]
fn detached_descendant_stop_requires_current_epoch_exit_proof() {
    for resumed in [false, true] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let root = claim_scoped(&mut s, 1000, &["delegate.task", "workspace.read"]);
        let child = delegate(&mut s, &root, 1001);
        let c = s.claim_next(1002).unwrap().unwrap();
        assert_eq!(c.task_id, child);
        s.mark_dispatch_active(&c.dispatch_id, 1003).unwrap();
        s.on_provider_idle(&c.dispatch_id, 1004).unwrap();
        // Persist the fixture representing detach_hibernated_worker's
        // successful tree-exit receipt for epoch 1.
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,workspace_identity,
            context_generation,foreground_state,liveness,updated_at)
            VALUES('detached',?1,'claude_code','1','default','w',1,'hibernated','exited_recoverable',1004)",[&c.dispatch_id]).unwrap();
        s.reconcile_detached_stopping_dispatches(1005).unwrap();
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [&c.dispatch_id],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "active"
        );
        if resumed {
            s.conn.execute("INSERT INTO resume_queue(run_id,task_id,dispatch_id,wake_generation,enqueued_at) VALUES(?1,?2,?3,1,1006)",
                params![c.run_id,c.task_id,c.dispatch_id]).unwrap();
            let next = s.claim_next(1007).unwrap().unwrap();
            assert!(next.resumed);
            assert_eq!(next.dispatch_id, c.dispatch_id);
            assert_eq!(next.epoch, c.epoch + 1);
            // Even an idle new turn must not reuse epoch 1's exit proof.
            s.on_provider_idle(&c.dispatch_id, 1008).unwrap();
        }
        s.abandon_dispatch(&root.dispatch_id, 1009).unwrap();
        s.reconcile_detached_stopping_dispatches(1010).unwrap();
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [&c.dispatch_id],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            if resumed { "stopping" } else { "settled" }
        );
        if !resumed {
            assert_eq!(
                s.conn
                    .query_row("SELECT state FROM tasks WHERE id=?1", [&child], |r| r
                        .get::<_, String>(0))
                    .unwrap(),
                "cancelled"
            );
        }
    }
}

#[test]
fn caught_nested_abandonment_failure_cannot_commit_a_partial_cascade() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let root = claim_scoped(&mut s, 1000, &["delegate.task", "workspace.read"]);
    let child = delegate(&mut s, &root, 1001);
    s.conn
        .execute_batch(
            "CREATE TRIGGER fail_cancel BEFORE UPDATE OF state ON tasks
        WHEN NEW.state='cancelled' BEGIN SELECT RAISE(ABORT,'injected cancellation failure'); END;",
        )
        .unwrap();
    s.atomic(|s| {
        assert!(s.abandon_dispatch(&root.dispatch_id, 1002).is_err());
        // Intentionally retain the caller's own transaction.
        Ok(())
    })
    .unwrap();
    assert_eq!(
        s.conn
            .query_row(
                "SELECT state FROM dispatches WHERE id=?1",
                [&root.dispatch_id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "active"
    );
    assert_eq!(
        s.conn
            .query_row("SELECT state FROM tasks WHERE id=?1", [&child], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "ready"
    );
    assert!(
        super::grant_lineage::dispatch_binding(&s, &root.run_id, &root.dispatch_id, 1003).is_ok()
    );
    s.conn.execute_batch("DROP TRIGGER fail_cancel").unwrap();
    s.abandon_dispatch(&root.dispatch_id, 1004).unwrap();
    assert_eq!(
        s.conn
            .query_row("SELECT state FROM tasks WHERE id=?1", [&child], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "cancelled"
    );
}

#[test]
fn cancellation_and_worker_done_preserve_first_accepted_dispatch_outcome() {
    for done_first in [true, false] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let c = claim(&mut s, 1000);
        let mut done = WorkerDoneParams {
            dispatch_id: c.dispatch_id.clone(),
            task_id: c.task_id.clone(),
            revision: String::new(),
            outcome: WorkerOutcome::Succeeded,
            evidence_refs: vec![],
        };
        let rev = |s: &OrchestrationStore| {
            s.conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id=?1",
                    [&c.task_id],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap()
                .to_string()
        };
        if done_first {
            done.revision = rev(&s);
            s.worker_done(&done, 1001).unwrap();
            s.cancel_task(&c.task_id, 1002).unwrap();
        } else {
            s.cancel_task(&c.task_id, 1001).unwrap();
            done.revision = rev(&s);
            assert!(s.worker_done(&done, 1002).is_err());
        }
        s.confirm_stop(&c.dispatch_id, 1003).unwrap();
        assert_eq!(
            s.conn
                .query_row("SELECT state FROM tasks WHERE id=?1", [&c.task_id], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap(),
            if done_first { "completed" } else { "cancelled" }
        );
    }
}

#[test]
fn retry_rejects_delegation_whose_requested_scope_no_longer_fits_parent_ceiling() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let root = claim_scoped(&mut s, 1000, &["delegate.task", "workspace.read"]);
    let child = delegate(&mut s, &root, 1001);
    let c = s.claim_next(1002).unwrap().unwrap();
    s.mark_dispatch_active(&c.dispatch_id, 1003).unwrap();
    let revision = s
        .conn
        .query_row("SELECT revision FROM tasks WHERE id=?1", [&child], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();
    s.worker_done(
        &WorkerDoneParams {
            dispatch_id: c.dispatch_id.clone(),
            task_id: child.clone(),
            revision: revision.to_string(),
            outcome: WorkerOutcome::Failed,
            evidence_refs: vec![],
        },
        1004,
    )
    .unwrap();
    s.confirm_stop(&c.dispatch_id, 1005).unwrap();
    s.conn
        .execute(
            "UPDATE grants SET actions_json='[\"delegate.task\"]' WHERE id=?1",
            [grant(&s, &root.dispatch_id)],
        )
        .unwrap();
    // Parent itself is live, but this child's requested actions no longer
    // fit the parent delegation. Retry must not silently queue forever.
    assert!(
        super::grant_lineage::dispatch_binding(&s, &root.run_id, &root.dispatch_id, 1006).is_ok()
    );
    assert_eq!(
        s.retry_task(&child, 1006).unwrap_err().code,
        ErrorCode::Unauthorized
    );
    assert_eq!(
        s.conn
            .query_row("SELECT state FROM tasks WHERE id=?1", [&child], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "failed"
    );
}

#[test]
fn retry_reopens_settled_run_and_mints_new_attempt_without_reopening_archived_or_frozen() {
    let mut store = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut store, 1000);
    store.conn.execute("UPDATE dispatches SET state='settled',slot_held=0,outcome='failed',settled_at=1001 WHERE id=?1",
        [&c.dispatch_id]).unwrap();
    store
        .conn
        .execute(
            "UPDATE tasks SET state='failed',active_dispatch_id=NULL WHERE id=?1",
            [&c.task_id],
        )
        .unwrap();
    store.settle_terminal_run(&c.run_id, 1002).unwrap().unwrap();
    store.retry_task(&c.task_id, 1003).unwrap();
    assert_eq!(
        store
            .conn
            .query_row("SELECT state FROM runs WHERE id=?1", [&c.run_id], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
        "active"
    );
    let retry = store.claim_next(1004).unwrap().unwrap();
    assert_eq!(retry.task_id, c.task_id);
    assert_ne!(retry.dispatch_id, c.dispatch_id);
    assert_eq!(retry.attempt_seq, c.attempt_seq + 1);
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT outcome FROM dispatches WHERE id=?1",
                [&c.dispatch_id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "failed"
    );
    store.conn.execute("UPDATE dispatches SET state='settled',slot_held=0,outcome='failed',settled_at=1005 WHERE id=?1",
        [&retry.dispatch_id]).unwrap();
    store
        .conn
        .execute(
            "UPDATE tasks SET state='failed',active_dispatch_id=NULL WHERE id=?1",
            [&retry.task_id],
        )
        .unwrap();
    store.settle_terminal_run(&c.run_id, 1006).unwrap().unwrap();
    store.archive_run(&c.run_id, 1007).unwrap();
    assert!(store.retry_task(&c.task_id, 1008).is_err());
    store
        .conn
        .execute("UPDATE runs SET state='frozen' WHERE id=?1", [&c.run_id])
        .unwrap();
    assert_eq!(
        store.retry_task(&c.task_id, 1009).unwrap_err().code,
        ErrorCode::ProfileChanged
    );
    assert!(store.claim_next(1010).unwrap().is_none());
}

#[test]
fn retry_preserves_unknown_effect_reason_for_frozen_crash_recovery() {
    let mut s = OrchestrationStore::open_in_memory("new-generation").unwrap();
    let c = claim(&mut s, 1000);
    s.prepare_effect(
        "worker",
        "supervised",
        &EffectIntent {
            operation_id: "unknown-write".into(),
            run_id: c.run_id.clone(),
            task_id: c.task_id.clone(),
            dispatch_id: c.dispatch_id.clone(),
            request_id: "request".into(),
            kind: "external.write".into(),
            target_ref: "target".into(),
        },
        1001,
    )
    .unwrap();
    s.mark_effect_dispatched("unknown-write", 1002).unwrap();
    // Same durable transitions as reopening the writer after a crashed
    // generation, without spawning or killing another process locally.
    s.atomic(|s| {
        s.reconcile_generation_authorizations(1003)?;
        s.recover_unsettled_effects(1003)?;
        s.abandon_dispatch(&c.dispatch_id, 1003)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        s.retry_task(&c.task_id, 1004).unwrap_err().code,
        ErrorCode::EffectUnknown
    );
    let (state, task, dispatch, effect): (String, String, String, String) = s
        .conn
        .query_row(
            "SELECT r.state,t.state,d.state,e.state FROM runs r JOIN tasks t ON t.run_id=r.id
         JOIN dispatches d ON d.task_id=t.id JOIN effects e ON e.dispatch_id=d.id
         WHERE e.operation_id='unknown-write'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (
            state.as_str(),
            task.as_str(),
            dispatch.as_str(),
            effect.as_str()
        ),
        ("frozen", "failed", "fenced", "unknown")
    );
    assert!(s.claim_next(1005).unwrap().is_none());
}

#[test]
fn approval_waiting_for_writer_cannot_use_prelock_timestamp() {
    let svc = Arc::new(OrchestrationService::open_in_memory("g").unwrap());
    let now = now_ms();
    let c = svc.commit(|s| Ok(claim(s, now))).unwrap();
    let expires = now_ms() + 400;
    let plan = OperationPlan {
        run_id: c.run_id,
        task_id: c.task_id,
        dispatch_id: c.dispatch_id,
        target_id: "target".into(),
        command: "notification.send".into(),
        canonical_args: json!({}),
        person_only: true,
        owner_label: "main".into(),
        preview: json!({"action":"test"}),
        expires_at_ms: Some(expires),
    };
    let (id, hash, _) = svc.commit(|s| s.create_approval(&plan, now_ms())).unwrap();
    let writer = svc.store_guard().unwrap();
    let gate = Arc::new(Barrier::new(2));
    let caller = svc.clone();
    let start = gate.clone();
    let approval = id.clone();
    let worker = std::thread::spawn(move || {
        start.wait();
        caller.execute(&AuthenticatedPrincipal::desktop_human("main",now_ms()),OrchestrationRequest{
            protocol:ORCHESTRATION_PROTOCOL_V1.into(),request_id:"queued-approval".into(),command:"approval.decide".into(),
            params:json!({"approvalId":approval,"expectedRevision":1,"expectedOwnerLabel":"main",
                "previewHash":hash,"decision":"allow"})
        })
    });
    gate.wait();
    // Hold the real writer across the expiry boundary while the wire request
    // waits. No external effects or native process launch.
    while now_ms() <= expires {
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(writer);
    let response = worker.join().unwrap();
    assert!(
        !response.ok,
        "expired approval must not be accepted: {response:?}"
    );
    assert_eq!(response.error.unwrap().code, ErrorCode::Expired);
    svc.with_store(|s| {
        let state = s
            .conn
            .query_row("SELECT state FROM approvals WHERE id=?1", [&id], |r| {
                r.get::<_, String>(0)
            })
            .unwrap();
        assert_ne!(state, "allowed");
        Ok(())
    })
    .unwrap();
}
