use super::*;
use crate::orchestration::store::schema::initialize_connection;
use rusqlite::params;

fn fixture(recursive: bool) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    initialize_connection(&db).unwrap();
    db.pragma_update(None, "recursive_triggers", recursive)
        .unwrap();
    db.execute_batch(r#"INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('run','project','main','test','owner','reader','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,active_dispatch_id,created_at,updated_at)
        VALUES('task','run','test','reader','main','{"planOnly":false}','[]','running','dispatch',2,2);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,epoch,state,slot_held,created_at)
        VALUES('dispatch','task',1,'reader','local','workspace','grant',3,'active',1,3);
        INSERT INTO settings VALUES('worker.session.plan.v1.task',
            '{"generation":"g","run":"run","agent":"reader","action":"read"}',4);"#).unwrap();
    db
}

const INSERT: &str = "INSERT OR REPLACE INTO worker_session_receipts VALUES(
    ?1,'g','task','dispatch',3,'read',?2,'reading',10,10,20)";

fn start(db: &Connection, id: &str) {
    assert_eq!(db.execute(INSERT, params![id, "a".repeat(64)]).unwrap(), 1);
}

fn state(db: &Connection, id: &str) -> (String, String) {
    db.query_row(
        "SELECT state,target_digest FROM worker_session_receipts WHERE operation_id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn assert_start_denied(db: &Connection, sql: &str) {
    let error = db
        .execute(sql, params!["other", "b".repeat(64)])
        .unwrap_err();
    assert!(
        error.to_string().contains("invalid worker session start"),
        "{sql}: {error}"
    );
}

#[test]
fn r1361_same_dispatch_cannot_replace_an_active_row_through_the_partial_index() {
    for recursive in [true, false] {
        let db = fixture(recursive);
        start(&db, "original");
        for current in ["reading", "ready"] {
            if current == "ready" {
                db.execute("UPDATE worker_session_receipts SET state='ready'", [])
                    .unwrap();
            }
            assert_start_denied(&db, INSERT);
            assert_eq!(state(&db, "original"), (current.into(), "a".repeat(64)));
        }
        assert!(
            db.execute("DELETE FROM worker_session_receipts", [])
                .unwrap_err()
                .to_string()
                .contains("retain worker session")
        );
        db.execute("UPDATE worker_session_receipts SET state='consumed'", [])
            .unwrap();
        start(&db, "next");
        assert_eq!(state(&db, "original").0, "consumed");
        assert_eq!(state(&db, "next").0, "reading");
    }
}

#[test]
fn r1361_history_survives_reused_keys_explicit_rowid_remaps_and_direct_delete() {
    for recursive in [true, false] {
        let db = fixture(recursive);
        start(&db, "original");
        db.execute("UPDATE worker_session_receipts SET state='interrupted'", [])
            .unwrap();
        let by_key = db
            .execute(INSERT, params!["original", "b".repeat(64)])
            .unwrap_err();
        assert!(by_key.to_string().contains("invalid worker session start"));
        assert_start_denied(&db,&INSERT.replace("receipts VALUES(", "receipts(rowid,operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,state,started_at,updated_at,expires_at) VALUES((SELECT rowid FROM worker_session_receipts),"));
        assert!(
            db.execute("DELETE FROM worker_session_receipts", [])
                .is_err()
        );
        start(&db, "next");
        for field in [
            "rowid=(SELECT rowid FROM worker_session_receipts WHERE operation_id='original')",
            "operation_id=NULL",
            "operation_id='original'",
            "rowid=rowid+20",
        ] {
            let error=db.execute(&format!("UPDATE OR REPLACE worker_session_receipts SET state='ready',{field} WHERE operation_id='next'"),[]).unwrap_err();
            assert!(
                error.to_string().contains("stale worker session"),
                "{field}: {error}"
            );
        }
        assert_eq!(
            state(&db, "original"),
            ("interrupted".into(), "a".repeat(64))
        );
        assert_eq!(state(&db, "next").0, "reading");
    }
}

#[test]
fn r1361_new_receipts_require_original_open_time_state_generation_and_plan() {
    let db = fixture(false);
    for (key, substitute) in [
        ("'g'", "'replaced'"),
        ("'task'", "'wrong'"),
        ("'dispatch'", "'older'"),
        (",3,", ",4,"),
        ("'read'", "'send'"),
        ("'reading'", "'consumed'"),
        ("'reading'", "'ready'"),
        ("?2", "upper(?2)"),
        ("?2", "?2||char(0)||'hidden'"),
        (",10,10,20", ",10,11,20"),
        (",10,10,20", ",10,10,9"),
    ] {
        assert_start_denied(&db, &INSERT.replace(key, substitute));
    }
    for id in [None, Some(""), Some("approved\0suffix")] {
        assert!(db.execute(INSERT, params![id, "a".repeat(64)]).is_err());
    }
    start(&db, "approved");
}

#[test]
fn r1361_explicit_nonpositive_rowids_cannot_preempt_the_next_implicit_insert() {
    for recursive in [true, false] {
        let db = fixture(recursive);
        for rowid in [-2, -1, 0] {
            let sql=INSERT.replace("receipts VALUES(",
                &format!("receipts(rowid,operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,state,started_at,updated_at,expires_at) VALUES({rowid},"));
            assert_start_denied(&db, &sql);
        }
        start(&db, "approved");
        let rowid: i64 = db
            .query_row("SELECT rowid FROM worker_session_receipts", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(rowid > 0);
        db.execute_batch("DROP TRIGGER check_worker_session_rowid")
            .unwrap();
        assert!(migrate(&db, 40).is_err());
    }
}

#[test]
fn r1361_closing_or_reassigning_the_dispatch_cannot_create_a_fresh_read() {
    let db = fixture(true);
    for mutation in [
        "UPDATE runs SET state='settled'",
        "UPDATE tasks SET active_dispatch_id=NULL",
        "UPDATE tasks SET state='cancelled'",
        "UPDATE tasks SET agent_id='other'",
        "UPDATE tasks SET spec_json='{}'",
        "UPDATE tasks SET spec_json=json_object('planOnly',0)",
        "UPDATE dispatches SET epoch=4",
        "UPDATE dispatches SET slot_held=0",
        "UPDATE dispatches SET fenced_at=5",
        "UPDATE dispatches SET state='fenced'",
        "DELETE FROM settings WHERE key='worker.session.plan.v1.task'",
        "UPDATE settings SET value_json=json_set(value_json,'$.generation','other') WHERE key='worker.session.plan.v1.task'",
    ] {
        db.execute_batch("SAVEPOINT changed").unwrap();
        assert_eq!(db.execute(mutation, []).unwrap(), 1);
        assert_start_denied(&db, INSERT);
        db.execute_batch("ROLLBACK TO changed; RELEASE changed")
            .unwrap();
    }
    start(&db, "approved");
}

#[test]
fn r1361_disabled_access_does_not_block_withdrawal_or_interrupted_recovery() {
    for (prior, next) in [
        ("reading", "interrupted"),
        ("cancelling", "unconfirmed"),
        ("ready", "revoked"),
    ] {
        let db = fixture(false);
        start(&db, "original");
        if prior != "reading" {
            db.execute("UPDATE worker_session_receipts SET state=?1", [prior])
                .unwrap();
        }
        db.execute_batch("DELETE FROM settings WHERE key='worker.session.plan.v1.task'; UPDATE dispatches SET slot_held=0,state='fenced'").unwrap();
        db.execute(
            "UPDATE worker_session_receipts SET state=?1,updated_at=50",
            [next],
        )
        .unwrap();
        assert_eq!(state(&db, "original").0, next);
        assert!(
            db.execute("UPDATE worker_session_receipts SET state='ready'", [])
                .is_err()
        );
    }
}

fn legacy(db: &Connection) {
    db.execute_batch(
        "DROP TRIGGER IF EXISTS check_worker_session_rowid;
        DROP TRIGGER begin_worker_session;DROP TRIGGER retain_worker_session;
        DROP TRIGGER guard_worker_session;
        CREATE TRIGGER guard_worker_session BEFORE UPDATE ON worker_session_receipts
          BEGIN SELECT RAISE(ABORT,'old guard'); END;
        PRAGMA user_version=39;",
    )
    .unwrap();
}

#[test]
fn r1361_upgrade_preserves_older_rows_and_cannot_infer_a_new_authorization() {
    let db = fixture(false);
    legacy(&db);
    start(&db, "old");
    db.execute(
        "DELETE FROM settings WHERE key='worker.session.plan.v1.task'",
        [],
    )
    .unwrap();
    migrate(&db, 39).unwrap();
    migrate(&db, 40).unwrap();
    assert_eq!(state(&db, "old"), ("reading".into(), "a".repeat(64)));
    db.execute(
        "UPDATE worker_session_receipts SET state='interrupted', updated_at=21",
        [],
    )
    .unwrap();
    assert_start_denied(&db, INSERT);
    assert!(
        db.execute("DELETE FROM worker_session_receipts", [])
            .is_err()
    );
    let times: (i64, i64, i64) = db
        .query_row(
            "SELECT started_at,updated_at,expires_at FROM worker_session_receipts",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(times, (10, 21, 20));
}

#[test]
fn r1361_migration_rolls_back_the_previous_guard_and_rejects_damaged_reopens() {
    let db = fixture(false);
    legacy(&db);
    start(&db, "old");
    db.execute_batch("CREATE TRIGGER retain_worker_session BEFORE DELETE ON worker_session_receipts BEGIN SELECT 1; END").unwrap();
    assert!(migrate(&db, 39).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        39
    );
    let error = db
        .execute("UPDATE worker_session_receipts SET state='interrupted'", [])
        .unwrap_err();
    assert!(error.to_string().contains("old guard"));
    db.execute_batch("DROP TRIGGER retain_worker_session")
        .unwrap();
    migrate(&db, 39).unwrap();
    db.execute_batch("DROP TRIGGER begin_worker_session")
        .unwrap();
    assert!(migrate(&db, 40).is_err());
    assert_eq!(state(&db, "old").0, "reading");
}
