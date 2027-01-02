//! Terminal evidence for a second direct-child attempt. All data is
//! synthetic and the database is local to the test.
use super::Child;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

struct History {
    db: Connection,
    child: Child,
}

impl History {
    fn new() -> Self {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"CREATE TABLE dispatches(id TEXT,task_id TEXT,state TEXT,outcome TEXT,slot_held INTEGER,
                fenced_at INTEGER,settled_at INTEGER,grant_set_id TEXT,attempt_seq INTEGER,agent_id TEXT,
                epoch INTEGER,environment_id TEXT,created_at INTEGER,submission TEXT);
            CREATE TABLE grants(id TEXT,dispatch_id TEXT,parent_grant_id TEXT,run_id TEXT,actions_json TEXT,revoked_at INTEGER);
            CREATE TABLE delegated_tasks(task_id TEXT, grant_id TEXT);
            CREATE TABLE tasks(id TEXT,run_id TEXT,agent_id TEXT,state TEXT,active_dispatch_id TEXT,
                 attempt_count INTEGER,failure_reason TEXT,retry_failure_streak INTEGER,updated_at INTEGER);
            CREATE TABLE effects(dispatch_id TEXT,state TEXT);
            CREATE TABLE fenced_dispatch_exits(dispatch_id TEXT PRIMARY KEY,confirmed_at_ms INTEGER NOT NULL,pid INTEGER);
            CREATE TABLE events(seq INTEGER PRIMARY KEY,generation TEXT,run_id TEXT,entity_id TEXT,
                revision INTEGER,event_type TEXT,projection_json TEXT,created_at INTEGER);
            INSERT INTO grants VALUES('g1','first','owner','r','["worktree:read"]',105);
            INSERT INTO grants VALUES('g2','current','owner','r','["worktree:read"]',110);
            INSERT INTO tasks VALUES('child','r','Codex','failed',NULL,2,NULL,0,110);
            INSERT INTO delegated_tasks VALUES('child','owner');
            INSERT INTO dispatches VALUES('first','child','settled','cancelled',0,NULL,105,'g1',1,'Codex',1,'local',101,'accepted');
            INSERT INTO dispatches VALUES('current','child','settled','failed',0,NULL,110,'g2',2,'Codex',1,'local',105,'accepted');"#,
        ).unwrap();
        let history = Self {
            db,
            child: Child {
                id: "child".into(),
                agent: "Codex".into(),
                title: "internal".into(),
                branch: "topic".into(),
                created: 100,
                state: "failed".into(),
                attempt: 2,
                active: None,
            },
        };
        history.event("first", "dispatch.claimed", 2, 101, json!({
            "dispatchId":"first","taskId":"child","attemptSeq":1,"branch":"topic","slotHeld":true
        }));
        history.event(
            "first",
            "dispatch.settled",
            2,
            105,
            json!({
                "dispatchId":"first","taskId":"child","taskState":"cancelled","promotedTasks":[]
            }),
        );
        history.event(
            "child",
            "task.retried",
            1,
            105,
            json!({"taskId":"child","state":"ready"}),
        );
        history.event("current", "dispatch.claimed", 5, 105, json!({
            "dispatchId":"current","taskId":"child","attemptSeq":2,"branch":"topic","slotHeld":true
        }));
        history
    }

    fn event(&self, entity: &str, kind: &str, revision: i64, at: i64, detail: Value) {
        let run = (kind != "task.retried").then_some("r");
        self.db
            .execute(
                "INSERT INTO events VALUES(NULL,'gen',?1,?2,?3,?4,?5,?6)",
                params![run, entity, revision, kind, detail.to_string(), at],
            )
            .unwrap();
    }

    fn failed_start(&self, reason: &str) {
        self.db
            .execute(
                "UPDATE tasks SET failure_reason=?1,retry_failure_streak=1",
                [reason],
            )
            .unwrap();
        self.db
            .execute(
                "UPDATE dispatches SET submission='prepared' WHERE id='current'",
                [],
            )
            .unwrap();
        self.event(
            "child",
            "task.start_failed",
            1,
            110,
            json!({
                "taskId":"child","dispatchId":"current","streak":1,"reason":reason
            }),
        );
    }

    fn actor(&self, kind: &str) {
        self.event(
            "current",
            "dispatch.active",
            1,
            110,
            json!({"dispatchId":"current","taskId":"child"}),
        );
        let (stop, reason) = match kind {
            "dispatch.auth_required" => ("authentication_failed", "AUTH_REQUIRED"),
            "dispatch.exited_without_done" => ("exit", "ACTOR_EXITED_WITHOUT_WORKER_DONE"),
            _ => ("internal reason", "internal reason"),
        };
        self.db
            .execute("UPDATE tasks SET failure_reason=?1", [reason])
            .unwrap();
        self.event(
            "current",
            kind,
            1,
            110,
            json!({
                "taskId":"child","dispatchId":"current","stopReason":stop,"failureReason":reason,
                "outcome":"failed","confirmedExited":true,"fullyPreserved":false
            }),
        );
    }

    fn result(&self) -> Option<(&'static str, &'static str)> {
        self.child.progress_at(&self.db, "gen", "r", 120).ok()
    }
}

#[test]
fn r2841_reports_a_permanent_second_start_failure_then_the_next_owner_retry() {
    let mut history = History::new();
    history.failed_start("orch.error.pinnedRepoUnavailable");
    assert_eq!(history.result(), Some(("finished", "failed")));
    history.child.state = "ready".into();
    history
        .db
        .execute("UPDATE tasks SET state='ready',failure_reason=NULL", [])
        .unwrap();
    history.event(
        "child",
        "task.retried",
        1,
        110,
        json!({"taskId":"child","state":"ready"}),
    );
    assert_eq!(history.result(), Some(("queued", "pending")));
}

#[test]
fn r2842_only_the_new_confirmed_actor_failure_supplies_a_result() {
    for kind in ["dispatch.auth_required", "dispatch.failed"] {
        let history = History::new();
        history.actor(kind);
        assert_eq!(history.result(), Some(("finished", "failed")));
        assert_eq!(history.result(), Some(("finished", "failed")));
        assert_eq!(
            history
                .db
                .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            6
        );
    }
}

#[test]
fn r2843_rejects_previous_attempts_invalid_exit_records_and_wrong_grants() {
    for mutation in [
        "DELETE FROM events WHERE seq=4",
        "DELETE FROM events WHERE seq=5",
        "UPDATE events SET seq=7 WHERE seq=5",
        "UPDATE events SET created_at=111 WHERE seq=5",
        "UPDATE events SET generation='old' WHERE seq=5",
        "UPDATE events SET run_id='other' WHERE seq=5",
        "UPDATE events SET entity_id='first' WHERE seq=5",
        "UPDATE events SET created_at=104 WHERE seq=5",
        "UPDATE events SET revision=2 WHERE seq=5",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','other') WHERE seq=5",
        "UPDATE events SET projection_json=json_set(projection_json,'$.dispatchId','first') WHERE seq=6",
        "UPDATE events SET projection_json=json_set(projection_json,'$.confirmedExited',json('false')) WHERE seq=6",
        "UPDATE events SET projection_json=json_set(projection_json,'$.failureReason','other') WHERE seq=6",
        "UPDATE events SET projection_json=json_set(projection_json,'$.stopReason','other') WHERE seq=6",
        "UPDATE events SET projection_json=json_set(projection_json,'$.outcome','succeeded') WHERE seq=6",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE seq=5",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE seq=6",
        "UPDATE tasks SET failure_reason='different'",
        "UPDATE tasks SET attempt_count=3",
        "UPDATE tasks SET retry_failure_streak=1",
        "UPDATE tasks SET updated_at=109",
        "UPDATE tasks SET active_dispatch_id='first'",
        "UPDATE grants SET revoked_at=NULL WHERE id='g2'",
        "UPDATE grants SET revoked_at=111 WHERE id='g2'",
        "UPDATE grants SET parent_grant_id='another' WHERE id='g2'",
        "UPDATE dispatches SET submission='sent_unobserved' WHERE id='current'",
        "UPDATE dispatches SET fenced_at=110 WHERE id='current'",
        "UPDATE dispatches SET slot_held=1 WHERE id='current'",
        "UPDATE dispatches SET state='active' WHERE id='first'",
        "INSERT INTO effects VALUES('current','unknown')",
    ] {
        let history = History::new();
        history.actor("dispatch.failed");
        assert_eq!(history.result(), Some(("finished", "failed")));
        history.db.execute(mutation, []).unwrap();
        assert_eq!(history.result(), None, "{mutation}");
    }
}

#[test]
fn r2843_confirmed_not_sent_requires_no_activation_on_the_same_dispatch() {
    let history = History::new();
    history.failed_start("orch.error.pinnedCommitMissing");
    history
        .db
        .execute(
            "UPDATE dispatches SET submission='confirmed_not_sent' WHERE id='current'",
            [],
        )
        .unwrap();
    assert_eq!(history.result(), Some(("finished", "failed")));
    history.event(
        "current",
        "dispatch.active",
        1,
        110,
        json!({"dispatchId":"current","taskId":"child"}),
    );
    assert_eq!(history.result(), None);
}

#[test]
fn r2843_auth_required_needs_the_original_confirmed_failure_marker() {
    for mutation in [
        "UPDATE tasks SET failure_reason='renamed';
         UPDATE events SET projection_json=json_set(projection_json,'$.failureReason','renamed') WHERE seq=6",
        "UPDATE events SET projection_json=json_remove(projection_json,'$.fullyPreserved') WHERE seq=6",
        "UPDATE events SET projection_json=json_set(projection_json,'$.outcome','cancelled') WHERE seq=6",
        r#"UPDATE events SET projection_json='{"confirmedExited":false,'||substr(projection_json,2) WHERE seq=6"#,
        "UPDATE events SET projection_json=json_set(projection_json,'$.extra','conflict') WHERE seq=6",
    ] {
        let history = History::new();
        history.actor("dispatch.auth_required");
        assert_eq!(history.result(), Some(("finished", "failed")));
        history.db.execute_batch(mutation).unwrap();
        assert_eq!(history.result(), None, "{mutation}");
    }
}

#[test]
fn r2844_distinguishes_permanent_start_failure_from_automatic_retry_and_unknown_exit() {
    let temporary = History::new();
    temporary.failed_start("temporary");
    assert_eq!(temporary.result(), None);
    let unknown = History::new();
    unknown.actor("dispatch.exited_without_done");
    assert_eq!(unknown.result(), None);
    let history = History::new();
    history.failed_start("orch.error.unsupportedAgent");
    assert_eq!(history.result(), Some(("finished", "failed")));
    history
        .db
        .execute("UPDATE tasks SET retry_failure_streak=2", [])
        .unwrap();
    assert_eq!(history.result(), None);
    history
        .db
        .execute("UPDATE tasks SET retry_failure_streak=1", [])
        .unwrap();
    history
        .db
        .execute(
            "UPDATE dispatches SET submission='sent_unobserved' WHERE id='current'",
            [],
        )
        .unwrap();
    assert_eq!(history.result(), None);
}

#[test]
fn r2844_keeps_the_original_worker_report_and_does_not_promote_missing_or_ambiguous_exits() {
    let history = History::new();
    history.event(
        "current",
        "dispatch.settled",
        2,
        110,
        json!({
            "taskId":"child","dispatchId":"current","taskState":"failed","promotedTasks":[]
        }),
    );
    assert_eq!(history.result(), Some(("finished", "failed")));
    history.actor("dispatch.failed");
    assert_eq!(history.result(), None);
}

#[path = "delegate_success_status_tests.rs"]
mod success;
