//! The real ready-receipt SQL with a disposable SQLite event history.
//! No task, budget, grant, provider or account is created by this read.
use super::*;

fn fixture() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(r#"
      CREATE TABLE tasks(id TEXT,run_id TEXT,agent_id TEXT,title TEXT,branch TEXT,state TEXT,active_dispatch_id TEXT,attempt_count INTEGER,revision INTEGER,created_at INTEGER,updated_at INTEGER);
      CREATE TABLE dispatches(id TEXT,task_id TEXT);
      CREATE TABLE task_deps(task_id TEXT,depends_on_task_id TEXT);
      CREATE TABLE events(seq INTEGER PRIMARY KEY,generation TEXT,run_id TEXT,entity_id TEXT,revision INTEGER,event_type TEXT,projection_json TEXT,created_at INTEGER);
      INSERT INTO tasks VALUES('child','r','Codex','sample','topic','ready',NULL,0,1,101,101);
    "#).unwrap();
    db.execute("INSERT INTO events VALUES(2,'gen','r','child',1,'task.ready',?1,101)",
      [json!({"taskId":"child","runId":"r","title":"sample","agentId":"Codex","state":"ready","branch":"topic"}).to_string()]).unwrap();
    db
}
fn proof(db: &Connection, now: i64) -> Result<String> {
    proof_at(db, "gen", "r", "child", "Codex", now)
}

#[test]
fn r2946_ready_original_issuance_survives_a_real_shaped_queued_cancel_and_retry() {
    let db = fixture();
    let original = proof(&db, 110).unwrap();
    assert_eq!(original, proof(&db, 120).unwrap());
    db.execute(
        "INSERT INTO events VALUES(3,'gen','r','child',1,'task.cancel_requested',?1,102)",
        [json!({"taskId":"child","activeDispatchId":null}).to_string()],
    )
    .unwrap();
    db.execute(
        "UPDATE tasks SET state='cancelled',revision=2,updated_at=102",
        [],
    )
    .unwrap();
    assert!(proof(&db, 120).is_err());
    db.execute(
        "INSERT INTO events VALUES(4,'gen',NULL,'child',1,'task.retried',?1,103)",
        [json!({"taskId":"child","state":"ready"}).to_string()],
    )
    .unwrap();
    db.execute(
        "UPDATE tasks SET state='ready',revision=3,updated_at=103",
        [],
    )
    .unwrap();
    // Retry is not a fresh creation receipt; the existing hold and grant
    // gates remain the caller's responsibility, never synthesised here.
    assert_eq!(proof(&db, 120).unwrap(), original);
    db.execute("UPDATE events SET seq=10 WHERE event_type='task.ready'", [])
        .unwrap();
    assert!(
        proof(&db, 120).is_err(),
        "a reordered ready receipt after cancellation/retry is not original"
    );
    db.execute("UPDATE events SET seq=2 WHERE event_type='task.ready'", [])
        .unwrap();
    assert_eq!(proof(&db, 120).unwrap(), original);
    db.execute("INSERT INTO events SELECT 5,generation,run_id,'other',revision,event_type,projection_json,created_at FROM events WHERE seq=2",[]).unwrap();
    assert_eq!(proof(&db, 120).unwrap(), original);
}

#[test]
fn r2947_ready_origin_requires_exact_unique_canonical_original_not_creation_or_promotion() {
    for damage in [
        "DELETE FROM events WHERE event_type='task.ready'",
        "UPDATE events SET run_id='other'",
        "UPDATE events SET generation='other'",
        "UPDATE events SET entity_id='other'",
        "UPDATE events SET revision=2",
        "UPDATE events SET created_at=102",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','foreign')",
        "UPDATE events SET projection_json=json_set(projection_json,'$.runId','foreign')",
        "UPDATE events SET projection_json=json_set(projection_json,'$.title','other')",
        "UPDATE events SET projection_json=json_set(projection_json,'$.agentId','other')",
        "UPDATE events SET projection_json=json_set(projection_json,'$.branch','other')",
        "UPDATE events SET projection_json=json_set(projection_json,'$.state','pending')",
        "UPDATE events SET projection_json=substr(projection_json,1,length(projection_json)-1)||',\"taskId\":\"child\"}'",
        "UPDATE events SET event_type='task.created'",
        "UPDATE events SET projection_json=json_object('taskId','child','unlockedBy','other')",
        "INSERT INTO events SELECT 3,generation,'foreign',entity_id,revision,event_type,projection_json,created_at FROM events",
        "INSERT INTO events SELECT 3,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events",
        "INSERT INTO events SELECT 3,generation,run_id,entity_id,revision,'task.created',projection_json,created_at FROM events",
        "UPDATE events SET projection_json=printf('%70000s','x')",
        "UPDATE tasks SET attempt_count=1",
        "INSERT INTO dispatches VALUES('prior','child')",
        "INSERT INTO events SELECT 3,generation,run_id,entity_id,revision,'task.start_failed',projection_json,created_at FROM events",
        "INSERT INTO task_deps VALUES('child','foreign')",
    ] {
        let db = fixture();
        assert!(proof(&db, 120).is_ok());
        db.execute_batch(damage).unwrap();
        assert!(proof(&db, 120).is_err(), "{damage}");
    }
}

#[test]
fn r2948_ready_fingerprint_binds_exact_creation_sequence_without_reissuing() {
    let db = fixture();
    let before = proof(&db, 120).unwrap();
    db.execute("UPDATE events SET seq=10 WHERE seq=2", [])
        .unwrap();
    let after = proof(&db, 120).unwrap();
    assert_ne!(after, before);
    assert_eq!(proof(&db, 130).unwrap(), after);
    assert_eq!(
        db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM dispatches", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn r2947_orphan_original_claim_or_activation_each_contradicts_never_dispatched_ready() {
    for (kind, rev, body) in [
        (
            "dispatch.claimed",
            2,
            json!({"dispatchId":"orphan","taskId":"child","attemptSeq":1,"branch":"topic","slotHeld":true}),
        ),
        (
            "dispatch.active",
            1,
            json!({"dispatchId":"orphan","taskId":"child"}),
        ),
    ] {
        let db = fixture();
        let original = proof(&db, 120).unwrap();
        let unrelated = if kind == "dispatch.claimed" {
            json!({"dispatchId":"other","taskId":"sibling","attemptSeq":1,"branch":"sibling","slotHeld":true})
        } else {
            json!({"dispatchId":"other","taskId":"sibling"})
        };
        db.execute(
            "INSERT INTO events VALUES(3,'gen','r','other',?1,?2,?3,102)",
            params![rev, kind, unrelated.to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO events VALUES(4,'gen','r','malformed',?1,?2,'{',102)",
            params![rev, kind],
        )
        .unwrap();
        db.execute(
            "INSERT INTO events VALUES(5,'old','r','orphan',?1,?2,?3,102)",
            params![rev, kind, body.to_string()],
        )
        .unwrap();
        assert_eq!(proof(&db, 120).unwrap(), original);
        assert_eq!(
            db.query_row("SELECT count(*) FROM dispatches", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        db.execute(
            "INSERT INTO events VALUES(6,'gen','r','orphan',?1,?2,?3,103)",
            params![rev, kind, body.to_string()],
        )
        .unwrap();
        assert!(
            proof(&db, 120).is_err(),
            "{kind} independently denies without a dispatch row"
        );
        db.execute("UPDATE events SET run_id='foreign' WHERE seq=6", [])
            .unwrap();
        assert!(
            proof(&db, 120).is_err(),
            "the same exact task cannot acquire a foreign run's claim"
        );
    }
}
