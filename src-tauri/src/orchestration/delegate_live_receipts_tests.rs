//! Real SQLite source-level active evidence checks. No actor, provider,
//! credential, permission, budget, or external command is run here.
use super::*;

fn fixture(tied: bool) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(r#"
        CREATE TABLE tasks(id TEXT,branch TEXT,created_at INTEGER,revision INTEGER,updated_at INTEGER,run_id TEXT,agent_id TEXT,state TEXT,attempt_count INTEGER,active_dispatch_id TEXT);
        CREATE TABLE dispatches(id TEXT,task_id TEXT,created_at INTEGER,attempt_seq INTEGER,epoch INTEGER,state TEXT,submission TEXT,slot_held INTEGER,fenced_at INTEGER,settled_at INTEGER,outcome TEXT,agent_id TEXT,environment_id TEXT);
        CREATE TABLE fenced_dispatch_exits(dispatch_id TEXT PRIMARY KEY,confirmed_at_ms INTEGER NOT NULL,pid INTEGER);
        CREATE TABLE events(seq INTEGER PRIMARY KEY,generation TEXT,run_id TEXT,entity_id TEXT,revision INTEGER,event_type TEXT,projection_json TEXT,created_at INTEGER);
        INSERT INTO tasks VALUES('child','topic',100,2,105,'r','Codex','running',1,'d');
        INSERT INTO dispatches VALUES('d','child',102,1,1,'active','accepted',1,NULL,NULL,NULL,'Codex','local');
    "#).unwrap();
    receipt(
        &db,
        1,
        "other",
        "dispatch.claimed",
        2,
        100,
        json!({"dispatchId":"other","taskId":"sibling","attemptSeq":1,"branch":"else","slotHeld":true}),
    );
    receipt(
        &db,
        2,
        "other",
        "dispatch.settled",
        2,
        101,
        json!({"dispatchId":"other","taskId":"sibling","taskState":"completed","promotedTasks":[]}),
    );
    receipt(
        &db,
        3,
        "sibling",
        "task.retried",
        1,
        102,
        json!({"taskId":"sibling","state":"ready"}),
    );
    receipt(
        &db,
        4,
        "d",
        "dispatch.claimed",
        2,
        102,
        json!({"dispatchId":"d","taskId":"child","attemptSeq":1,"branch":"topic","slotHeld":true}),
    );
    receipt(
        &db,
        5,
        "d",
        "dispatch.submission",
        1,
        102,
        json!({"dispatchId":"d","submission":"accepted"}),
    );
    receipt(
        &db,
        6,
        "d",
        "dispatch.active",
        1,
        if tied { 102 } else { 104 },
        json!({"dispatchId":"d","taskId":"child"}),
    );
    db
}
fn receipt(
    db: &Connection,
    seq: i64,
    entity: &str,
    kind: &str,
    rev: i64,
    at: i64,
    body: serde_json::Value,
) {
    db.execute(
        "INSERT INTO events VALUES(?1,'gen','r',?2,?3,?4,?5,?6)",
        params![seq, entity, rev, kind, body.to_string(), at],
    )
    .unwrap();
}
fn read(db: &Connection, now: i64) -> Result<String> {
    proof_at(db, "gen", "r", "child", "d", "Codex", now)
}

#[test]
fn r2936_active_original_claim_and_activation_are_ordered_and_fingerprint_stable() {
    for tied in [false, true] {
        let db = fixture(tied);
        let old = read(&db, 110).unwrap();
        assert_eq!(old, read(&db, 120).unwrap());
        assert_eq!(old.len(), 64);
        db.execute(
            "UPDATE events SET entity_id='child',event_type='task.cancel_requested',created_at=101,projection_json=?1 WHERE seq=3",
            [json!({"taskId":"child","activeDispatchId":null}).to_string()],
        )
        .unwrap();
        assert_eq!(
            old,
            read(&db, 120).unwrap(),
            "an earlier queued cancellation cannot replace this active claim"
        );
        // An unrelated prior sibling and legitimate same-ms submission do not
        // count as either the current claim or a contradiction.
        db.execute("UPDATE events SET seq=seq+10 WHERE entity_id='d'", [])
            .unwrap();
        assert_ne!(old, read(&db, 120).unwrap());
    }
}

#[test]
fn r2937_active_rows_and_grants_do_not_substitute_missing_or_wrong_original_receipts() {
    for damage in [
        "DELETE FROM events WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "DELETE FROM events WHERE entity_id='d' AND event_type='dispatch.active'",
        "UPDATE events SET generation='other' WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET run_id='other' WHERE entity_id='d' AND event_type='dispatch.active'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.branch','foreign') WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.dispatchId','other') WHERE entity_id='d' AND event_type='dispatch.active'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.attemptSeq',2) WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET projection_json=substr(projection_json,1,length(projection_json)-1)||',\"taskId\":\"child\"}' WHERE entity_id='d' AND event_type='dispatch.active'",
        "UPDATE events SET revision=2 WHERE entity_id='d' AND event_type='dispatch.active'",
        "UPDATE events SET revision=3 WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET revision=1 WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET entity_id='child',event_type='task.start_failed' WHERE seq=3",
        "UPDATE tasks SET updated_at=121 WHERE id='child'",
        "UPDATE events SET seq=20 WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET created_at=101 WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE events SET created_at=101 WHERE entity_id='d' AND event_type='dispatch.active'",
        "UPDATE events SET created_at=121 WHERE entity_id='d' AND event_type='dispatch.active'",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='d' AND event_type='dispatch.active'",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='d' AND event_type='dispatch.claimed'",
        "UPDATE dispatches SET epoch=2 WHERE id='d'",
        "UPDATE tasks SET attempt_count=2 WHERE id='child'",
        "UPDATE dispatches SET outcome='succeeded' WHERE id='d'",
        "UPDATE dispatches SET settled_at=105 WHERE id='d'",
        "INSERT INTO dispatches SELECT 'prior',task_id,created_at-1,0,epoch,'settled',submission,0,NULL,102,'failed',agent_id,environment_id FROM dispatches WHERE id='d'",
    ] {
        let db = fixture(false);
        assert!(read(&db, 120).is_ok());
        db.execute_batch(damage).unwrap();
        assert!(read(&db, 120).is_err(), "{damage}");
    }
}

#[test]
fn r2938_an_active_first_dispatch_cannot_have_a_current_terminal_or_resume_receipt() {
    for kind in [
        "dispatch.resumed",
        "dispatch.stopping",
        "dispatch.settled",
        "dispatch.failed",
        "dispatch.auth_required",
        "dispatch.exited_without_done",
        "dispatch.interrupted",
        "dispatch.fenced",
        "dispatch.disconnected_unverifiable",
        "dispatch.lease_lost",
        "dispatch.idle",
        "task.start_failed",
        "task.retried",
        "task.circuit_broken",
        "task.cancel_requested",
    ] {
        let db = fixture(true);
        receipt(
            &db,
            8,
            if kind.starts_with("task.") {
                "child"
            } else {
                "d"
            },
            kind,
            1,
            105,
            json!({"taskId":"child","dispatchId":"d"}),
        );
        assert!(read(&db, 110).is_err(), "{kind}");
    }
}

#[test]
fn r2938_fenced_exit_event_or_persisted_witness_each_deny_restored_active() {
    let db = fixture(false);
    assert!(read(&db, 120).is_ok());
    // The production record_fenced_exit event is deliberately run-less.
    db.execute(
        "INSERT INTO events VALUES(9,'gen',NULL,'d',1,'dispatch.fenced_exit_confirmed',?1,106)",
        [json!({"dispatchId":"d","confirmedAtMs":106}).to_string()],
    )
    .unwrap();
    assert!(read(&db, 120).is_err());
    db.execute(
        "DELETE FROM events WHERE event_type='dispatch.fenced_exit_confirmed'",
        [],
    )
    .unwrap();
    assert!(read(&db, 120).is_ok());
    db.execute("INSERT INTO fenced_dispatch_exits VALUES('d',106,42)", [])
        .unwrap();
    assert!(read(&db, 120).is_err());
    db.execute(
        "DELETE FROM fenced_dispatch_exits WHERE dispatch_id='d'",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO fenced_dispatch_exits VALUES('other',101,NULL)",
        [],
    )
    .unwrap();
    assert!(
        read(&db, 120).is_ok(),
        "another dispatch's exit is not this active receipt"
    );
}
