//! Acknowledgment and later settlement are independent durable facts.
//! Use only the existing synthetic diagnostic and disposable mailbox.
use super::*;
use crate::orchestration::{
    contract::{WorkerDoneParams, WorkerOutcome},
    handoff_release::outcome,
    store::OrchestrationStore,
};

fn task(tasks: &Value, id: &str) -> Value {
    tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
        .clone()
}

fn snapshot(f: &Fixture, window: &str, private: bool) -> Value {
    let store = f.owner.store_guard().unwrap();
    let before = store.watermark_seq().unwrap();
    let value = store
        .build_snapshot_for_window("sub-test".into(), window, private)
        .unwrap();
    assert_eq!(before, store.watermark_seq().unwrap());
    assert_eq!(value.watermark_seq, before.to_string());
    task(&value.tasks, &f.task)
}

fn read(f: &Fixture) -> Value {
    snapshot(f, "main", true)["handoffSettlement"].clone()
}

fn receive(f: &Fixture) -> String {
    let query = request(f);
    let op = f.operation();
    op.finish("permissions");
    let p = preview(f, &query);
    let reply = decide(f, &p, "native");
    assert!(reply.ok, "{reply:?}");
    let sent = reply.result.unwrap();
    assert!(read(f).is_null());
    consume(f, &p, &sent);
    let current = snapshot(f, "main", true);
    assert_eq!(current["handoff"]["deliveryState"], "injected");
    assert_eq!(current["handoff"]["deliveryId"], sent["deliveryId"]);
    assert!(current.get("handoffSettlement").is_none());
    p["targetThread"].as_str().unwrap().to_owned()
}

fn report(f: &Fixture, target: &str, result: Option<WorkerOutcome>) -> String {
    let (dispatch, revision): (String, i64) = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT active_dispatch_id,revision FROM tasks WHERE id=?1",
            [target],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    f.owner
        .commit(|store| {
            if let Some(outcome) = result {
                store.worker_done(
                    &WorkerDoneParams {
                        task_id: target.to_owned(),
                        dispatch_id: dispatch.clone(),
                        revision: revision.to_string(),
                        outcome,
                        evidence_refs: vec![],
                    },
                    now_ms(),
                )?;
            } else {
                store.cancel_task(target, now_ms())?;
            }
            Ok(())
        })
        .unwrap();
    dispatch
}

fn confirm(f: &Fixture, dispatch: &str) {
    f.owner
        .commit(|store| store.confirm_stop(dispatch, now_ms()))
        .unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn r2827_original_failure_survives_retry_and_is_private_to_the_owner() {
    let f = Fixture::new();
    let target = receive(&f);
    let first = report(&f, &target, Some(WorkerOutcome::Failed));
    assert!(read(&f).is_null());
    confirm(&f, &first);
    let value = read(&f);
    assert_eq!(value["outcome"], "failed");
    assert_eq!(value["attempt"], 1);
    assert_eq!(value["generation"], "g");
    assert_eq!(value["field"], "readIssue");
    assert_eq!(value["recipient"], target);
    assert_eq!(value["sourceTaskId"], f.task);
    assert_eq!(value.as_object().unwrap().len(), 13);
    assert!(value["receivedAtMs"].as_i64().unwrap() <= value["settledAtMs"].as_i64().unwrap());
    let seq = |key: &str| value[key].as_str().unwrap().parse::<u64>().unwrap();
    assert!(seq("receivedSeq") < seq("settledSeq"));
    for private in [first.as_str(), f.dispatch(), "postgresPermissions"] {
        assert!(!value.to_string().contains(private));
    }
    for (window, allow) in [("main", false), ("detached-2", true)] {
        let other = snapshot(&f, window, allow);
        assert!(other.get("handoffSettlement").is_none());
    }
    let ordinary = f
        .owner
        .store_guard()
        .unwrap()
        .list_tasks_json(None)
        .unwrap();
    assert!(task(&ordinary, &f.task).get("handoffSettlement").is_none());
    f.owner.commit(|s| s.retry_task(&target, now_ms())).unwrap();
    let claim = f.owner.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    assert_eq!(claim.task_id, target);
    assert_ne!(claim.dispatch_id, first);
    f.owner
        .commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();
    assert_eq!(read(&f), value);
    let second = report(&f, &target, Some(WorkerOutcome::Succeeded));
    confirm(&f, &second);
    let latest = f
        .owner
        .store_guard()
        .unwrap()
        .list_tasks_json(None)
        .unwrap();
    assert_eq!(task(&latest, &target)["state"], "completed");
    assert_eq!(task(&latest, &target)["attemptCount"], 2);
    assert_eq!(read(&f), value);
    assert_eq!(deliveries(&f), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn r2827_cancellation_requires_stop_confirmation_after_acknowledgment() {
    let f = Fixture::new();
    let target = receive(&f);
    let id = report(&f, &target, None);
    assert!(read(&f).is_null());
    confirm(&f, &id);
    assert_eq!(read(&f)["outcome"], "cancelled");
    assert_eq!(deliveries(&f), 1);
}

fn project(store: &OrchestrationStore, source: &str, now: i64) -> Value {
    let mut tasks = store.list_tasks_json(None).unwrap();
    outcome::project(store, &mut tasks, now);
    task(&tasks, source)["handoffSettlement"].clone()
}

#[tokio::test(flavor = "current_thread")]
async fn r2827_incomplete_duplicate_reordered_or_replaced_evidence_yields_no_result() {
    let f = Fixture::new();
    let target = receive(&f);
    let id = report(&f, &target, Some(WorkerOutcome::Succeeded));
    confirm(&f, &id);
    let value = read(&f);
    assert_eq!(value["outcome"], "succeeded");
    let store = f.owner.store_guard().unwrap();
    let at = value["settledAtMs"].as_i64().unwrap();
    assert!(project(&store, &f.task, at - 1).is_null());
    assert_eq!(project(&store, &f.task, at), value);
    const REPLACE_REASON: &str = "UPDATE worker_session_failures SET reason='route'";
    for sql in [
        "UPDATE events SET generation='other' WHERE event_type='handoff.injected'",
        "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.settled'",
        "UPDATE events SET revision=3 WHERE event_type='dispatch.settled'",
        "UPDATE events SET run_id='other' WHERE event_type='dispatch.stopping'",
        "UPDATE events SET created_at=0 WHERE event_type='dispatch.settled'",
        "UPDATE events SET seq=seq+10000 WHERE event_type='handoff.injected'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.extra',1) WHERE event_type='handoff.prepared'",
        "UPDATE events SET entity_id='other' WHERE event_type='domain.session.operation'",
        "UPDATE mailboxes SET next_seq=0 WHERE id=(SELECT target_thread FROM handoffs)",
        "UPDATE handoffs SET recipient_dispatch_id='other'",
        "UPDATE handoffs SET acked_consumer_generation=acked_consumer_generation+1",
        "UPDATE handoffs SET acked_by_principal='worker:other'",
        REPLACE_REASON,
        "UPDATE audit_log SET policy='worker.session.mysql.v1' WHERE policy='worker.session.postgres.v1'",
        "UPDATE messages SET payload_ref='{}' WHERE message_type='handoff.summary'",
        "UPDATE dispatches SET epoch=epoch+1 WHERE state='settled'",
        "UPDATE tasks SET attempt_count=2 WHERE state='completed'",
        "UPDATE tasks SET state='failed' WHERE state='completed'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
          SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE event_type='handoff.injected'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
          SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE event_type='dispatch.settled'",
    ] {
        store.conn.execute_batch("SAVEPOINT damaged").unwrap();
        if sql == REPLACE_REASON {
            let err = store.conn.execute(REPLACE_REASON, []).unwrap_err();
            assert_eq!(
                err.sqlite_error().map(|e| e.extended_code),
                Some(rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER)
            );
            assert_eq!(err.to_string(), "immutable failure reason");
            assert_eq!(project(&store, &f.task, at), value);

            // Exercise the separate read-side invariant with an already inconsistent
            // receipt, without removing a trigger or changing the durable table.
            // The transaction-local fixture starts with the unmodified evidence.
            store.conn.execute_batch(
                "CREATE TEMP TABLE worker_session_failures AS
                 SELECT operation_id,reason FROM main.worker_session_failures",
            ).unwrap();
            assert_eq!(project(&store, &f.task, at), value);
        }
        assert!(store.conn.execute(sql, []).unwrap() > 0, "{sql}");
        assert!(project(&store, &f.task, at).is_null(), "{sql}");
        store.conn.execute_batch("ROLLBACK TO damaged; RELEASE damaged").unwrap();
        assert_eq!(project(&store, &f.task, at), value);
    }
}
