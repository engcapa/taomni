//! Upgrade only disposable in-memory stores, including the ordinary path to
//! today's schema and the original transaction boundary at version 15.
use super::migrate_v15;
use crate::orchestration::store::schema::{ORCHESTRATION_SCHEMA_VERSION, initialize_connection};
use rusqlite::{Connection, params};

fn version(db: &Connection) -> i32 {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn legacy() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    // Stop the real initializer at its first v15 write. This leaves the
    // committed v14 schema, including all original columns and indexes.
    db.execute_batch("CREATE TABLE automation_run_budgets(unavailable INTEGER)")
        .unwrap();
    let error = initialize_connection(&db).unwrap_err();
    assert!(error.contains("schema v15"), "{error}");
    assert_eq!(version(&db), 14);
    db.execute_batch(
        "DROP TABLE automation_run_budgets;
         INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,
             policy_version,state,created_at)
           VALUES('r','p','main','budget','desktop-human','Codex','v1','active',1);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,
             created_at,updated_at)
           VALUES('t','r','task','Codex','main',
             '{\"kind\":\"cron\",\"triggerId\":\"nightly\",\"estimatedTurnNano\":\"25\",\"turnMode\":\"strict\"}',
             '[]','failed',1,2);",
    )
    .unwrap();
    db
}

fn dispatch(db: &Connection, id: &str) {
    db.execute(
        "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
            grant_set_id,state,submission,slot_held,created_at,fenced_at)
         VALUES(?1,'t',(SELECT count(*)+1 FROM dispatches),'Codex','local','wt','g',
            'fenced','accepted',1,100,105)",
        [id],
    )
    .unwrap();
}

fn event(db: &Connection, id: &str, at: i64) {
    db.execute(
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
         VALUES('old','r',?1,1,'dispatch.provider_binding_stopped',
           json_object('dispatchId',?1,'confirmedExited',json('true')),?2)",
        params![id, at],
    )
    .unwrap();
}

fn result(db: &Connection, id: &str) -> (i64, Option<i64>) {
    db.query_row(
        "SELECT d.slot_held,f.confirmed_at_ms FROM dispatches d
         LEFT JOIN fenced_dispatch_exits f ON f.dispatch_id=d.id WHERE d.id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

#[test]
fn r2591_pre_fence_observations_and_invalid_clocks_keep_the_original_slot() {
    let db = legacy();
    let cases = [
        (
            "rollback",
            "UPDATE dispatches SET created_at=110 WHERE id=?1",
        ),
        (
            "early",
            "UPDATE events SET created_at=104 WHERE entity_id=?1",
        ),
        (
            "missing",
            "UPDATE dispatches SET fenced_at=NULL WHERE id=?1",
        ),
        (
            "creation",
            "UPDATE dispatches SET created_at=100.5 WHERE id=?1",
        ),
        ("fence", "UPDATE dispatches SET fenced_at=105.5 WHERE id=?1"),
        (
            "text",
            "UPDATE events SET created_at='later' WHERE entity_id=?1",
        ),
        (
            "fraction",
            "UPDATE events SET created_at=106.5 WHERE entity_id=?1",
        ),
    ];
    for (id, change) in cases {
        dispatch(&db, id);
        event(&db, id, 106);
        assert_eq!(db.execute(change, [id]).unwrap(), 1);
    }
    migrate_v15(&db).unwrap();
    for (id, _) in cases {
        assert_eq!(result(&db, id), (1, None), "{id}");
    }
}

#[test]
fn r2592_keep_equal_timestamps_both_proof_kinds_and_latest_eligible_event() {
    let db = legacy();
    for id in ["same", "disconnect", "several", "idle"] {
        dispatch(&db, id);
        event(&db, id, 105);
    }
    event(&db, "several", 109);
    event(&db, "several", 107);
    event(&db, "several", 110);
    db.execute_batch(
        "INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,
             reserved_nano,state,reset_at_ms,updated_at_ms)
           VALUES('trigger:nightly','same','turn-1','100','25','unknown',200,105);
         UPDATE dispatches SET created_at=105 WHERE id='same';
         UPDATE dispatches SET slot_held=0 WHERE id='idle';
         UPDATE events SET event_type='dispatch.disconnected_unverifiable' WHERE entity_id='disconnect';
         UPDATE events SET created_at=110.5 WHERE entity_id='several' AND created_at=110;",
    )
    .unwrap();
    migrate_v15(&db).unwrap();
    assert_eq!(version(&db), 15);
    for id in ["same", "disconnect", "idle"] {
        assert_eq!(result(&db, id), (0, Some(105)), "{id}");
    }
    assert_eq!(result(&db, "several"), (0, Some(109)));
    let preserved: bool = db
        .query_row(
            "SELECT count(*)=1 FROM automation_run_budgets a
             JOIN budget_reservations b ON a.scope_key=b.scope_key
             WHERE a.run_id='r' AND a.trigger_id='nightly' AND a.scope_key='trigger:nightly'
               AND a.estimated_nano='25' AND a.turn_mode='strict'
               AND b.dispatch_id='same' AND b.turn_id='turn-1' AND b.state='unknown'
               AND b.reserved_nano='25' AND b.settled_nano IS NULL AND b.reset_at_ms=200",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(preserved);
}

#[test]
fn r2593_a_stored_row_alone_does_not_supply_the_original_exit_event() {
    let db = legacy();
    for id in [
        "other",
        "number",
        "kind",
        "invalid",
        "live",
        "slot",
        "conflict",
        "different",
        "absent",
    ] {
        dispatch(&db, id);
        if id != "absent" {
            event(&db, id, 106);
        }
    }
    db.execute_batch(
        "UPDATE events SET projection_json=json_set(projection_json,'$.dispatchId','absent')
           WHERE entity_id='other';
         UPDATE events SET projection_json=json_set(projection_json,'$.confirmedExited',1)
           WHERE entity_id='number';
         UPDATE events SET event_type='dispatch.failed' WHERE entity_id='kind';
         UPDATE events SET projection_json='invalid' WHERE entity_id='invalid';
         UPDATE dispatches SET state='active' WHERE id='live';
         UPDATE dispatches SET slot_held=2 WHERE id='slot';
         CREATE TABLE fenced_dispatch_exits(dispatch_id TEXT PRIMARY KEY REFERENCES dispatches(id)
           ON DELETE CASCADE,confirmed_at_ms INTEGER NOT NULL,pid INTEGER);
         INSERT INTO fenced_dispatch_exits VALUES('conflict',104,NULL),('different',108,NULL),
           ('absent',107,NULL);",
    )
    .unwrap();
    migrate_v15(&db).unwrap();
    for id in ["other", "number", "kind", "invalid", "live"] {
        assert_eq!(result(&db, id), (1, None), "{id}");
    }
    assert_eq!(result(&db, "slot"), (2, None));
    assert_eq!(result(&db, "conflict"), (1, Some(104)));
    assert_eq!(result(&db, "different"), (1, Some(108)));
    assert_eq!(result(&db, "absent"), (1, Some(107)));
}

#[test]
fn r2594_an_interrupted_slot_update_rolls_back_both_v15_tables_before_retry() {
    let db = legacy();
    dispatch(&db, "d");
    event(&db, "d", 106);
    db.execute_batch(
        "CREATE TRIGGER stop_reclaim BEFORE UPDATE OF slot_held ON dispatches
         BEGIN SELECT RAISE(ABORT,'injected failure'); END;",
    )
    .unwrap();
    assert!(
        initialize_connection(&db)
            .unwrap_err()
            .contains("injected failure")
    );
    assert_eq!(version(&db), 14);
    let intact: bool = db
        .query_row(
            "SELECT (SELECT slot_held FROM dispatches WHERE id='d')=1
            AND (SELECT count(*) FROM events WHERE entity_id='d')=1
            AND NOT EXISTS(SELECT 1 FROM sqlite_schema
                WHERE name IN ('fenced_dispatch_exits','automation_run_budgets'))",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(intact);
    db.execute_batch("DROP TRIGGER stop_reclaim").unwrap();
    initialize_connection(&db).unwrap();
    assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
    assert_eq!(result(&db, "d"), (0, Some(106)));
}

#[test]
fn r2595_v15_and_newer_databases_never_replay_exit_events_on_open() {
    let db = legacy();
    dispatch(&db, "old");
    event(&db, "old", 105);
    migrate_v15(&db).unwrap();
    dispatch(&db, "later");
    event(&db, "later", 106);
    event(&db, "old", 108);
    for _ in 0..2 {
        initialize_connection(&db).unwrap();
        assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
        assert_eq!(result(&db, "later"), (1, None));
        assert_eq!(result(&db, "old"), (0, Some(105)));
    }
}
