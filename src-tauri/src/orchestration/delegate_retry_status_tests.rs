//! Query the same read-only projection with a small event ledger. No actor,
//! credentials, external database or service is needed.
use super::Child;
use crate::orchestration::dispatch::start_failure_state;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

struct Fixture {
    db: Connection,
    child: Child,
}

impl Fixture {
    fn new(attempt: i64, outcome: &str) -> Self {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"CREATE TABLE dispatches(id TEXT,task_id TEXT,state TEXT,outcome TEXT,slot_held INTEGER,
                fenced_at INTEGER,settled_at INTEGER,grant_set_id TEXT,attempt_seq INTEGER,agent_id TEXT,
                epoch INTEGER,environment_id TEXT,created_at INTEGER);
            CREATE TABLE grants(id TEXT,dispatch_id TEXT,parent_grant_id TEXT,run_id TEXT,actions_json TEXT);
            CREATE TABLE delegated_tasks(task_id TEXT, grant_id TEXT);
            CREATE TABLE effects(dispatch_id TEXT,state TEXT);
            CREATE TABLE events(seq INTEGER PRIMARY KEY,generation TEXT,run_id TEXT,entity_id TEXT,
                revision INTEGER,event_type TEXT,projection_json TEXT,created_at INTEGER);
            INSERT INTO grants VALUES('g','d','parent','run','["worktree:read"]');
            INSERT INTO delegated_tasks VALUES('child','parent');"#,
        ).unwrap();
        for n in 1..=attempt {
            let id = if n == attempt {
                "d".into()
            } else {
                format!("old-{n}")
            };
            db.execute(
                "INSERT INTO dispatches VALUES(?1,'child','settled',?2,0,NULL,110,'g',?3,'Codex',1,'local',105)",
                params![id, outcome, n],
            ).unwrap();
        }
        let fixture = Self {
            db,
            child: Child {
                id: "child".into(),
                agent: "Codex".into(),
                title: "private".into(),
                branch: "topic".into(),
                created: 100,
                state: "ready".into(),
                attempt,
                active: None,
            },
        };
        fixture.event("d", "dispatch.claimed", 2, 105, json!({
            "dispatchId":"d","taskId":"child","attemptSeq":attempt,"branch":"topic","slotHeld":true
        }));
        fixture
    }

    fn event(&self, entity: &str, kind: &str, revision: i64, at: i64, detail: Value) {
        let run = (kind != "task.retried").then_some("run");
        self.db
            .execute(
                "INSERT INTO events VALUES(NULL,'gen',?1,?2,?3,?4,?5,?6)",
                params![run, entity, revision, kind, detail.to_string(), at],
            )
            .unwrap();
    }

    fn settle(&self, outcome: &str) {
        self.event(
            "d",
            "dispatch.settled",
            2,
            110,
            json!({
                "dispatchId":"d","taskId":"child","taskState":outcome,"promotedTasks":[]
            }),
        );
    }

    fn retry(&self, at: i64) {
        self.event(
            "child",
            "task.retried",
            1,
            at,
            json!({"taskId":"child","state":"ready"}),
        );
    }

    fn cancel(&self, dispatch: Option<&str>) {
        self.event(
            "child",
            "task.cancel_requested",
            1,
            110,
            json!({"taskId":"child","activeDispatchId":dispatch}),
        );
    }

    fn result(&self) -> Option<(&'static str, &'static str)> {
        self.child.progress_at(&self.db, "gen", "run", 120).ok()
    }
}

#[test]
fn r2816_cancelled_attempt_returns_to_queue_only_after_the_owners_retry() {
    for attempt in [1, 2, 3] {
        let f = Fixture::new(attempt, "cancelled");
        f.cancel(Some("d"));
        f.settle("cancelled");
        assert_eq!(f.result(), None);
        f.retry(110);
        assert_eq!(f.result(), Some(("queued", "pending")));
        assert_eq!(f.result(), Some(("queued", "pending")));
        assert_eq!(
            f.db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            4
        );
    }
}

#[test]
fn r2817_a_previous_retry_never_counts_for_the_latest_attempt() {
    let f = Fixture::new(2, "failed");
    f.db.execute("UPDATE events SET seq=4 WHERE seq=1", [])
        .unwrap();
    f.retry(104);
    f.db.execute("UPDATE events SET seq=2 WHERE seq=5", [])
        .unwrap();
    f.settle("failed");
    assert_eq!(f.result(), None);
    f.retry(110);
    assert_eq!(f.result(), Some(("queued", "pending")));
    f.cancel(Some("old-1"));
    assert_eq!(f.result(), None);
}

#[test]
fn r2817_same_millisecond_retry_cancel_and_retry_follow_event_order() {
    for previous in ["failed", "cancelled"] {
        let mut f = Fixture::new(2, previous);
        f.settle(previous);
        f.retry(110);
        f.cancel(None);
        assert_eq!(f.result(), None);
        f.child.state = "cancelled".into();
        assert_eq!(f.result(), Some(("finished", "cancelled")));
        f.retry(110);
        assert_eq!(f.result(), None);
        f.child.state = "ready".into();
        assert_eq!(f.result(), Some(("queued", "pending")));
    }
}

#[test]
fn r2818_failure_retries_reject_absent_wrong_and_ambiguous_evidence() {
    for mutation in [
        "DELETE FROM events WHERE seq=1",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE seq=1",
        "UPDATE events SET projection_json=json_set(projection_json,'$.slotHeld',json('false')) WHERE seq=1",
        "UPDATE events SET projection_json=json_set(projection_json,'$.branch','other') WHERE seq=1",
        "UPDATE events SET projection_json=json_set(projection_json,'$.promotedTasks',json('[1]')) WHERE seq=2",
        "DELETE FROM events WHERE seq=2",
        "DELETE FROM events WHERE seq=3",
        "UPDATE events SET seq=4 WHERE seq=2",
        "UPDATE events SET generation='other' WHERE seq=3",
        "UPDATE events SET run_id='other' WHERE seq=2",
        "UPDATE events SET run_id='other' WHERE seq=3",
        "UPDATE events SET revision=2 WHERE seq=3",
        "UPDATE events SET entity_id='other' WHERE seq=3",
        "UPDATE events SET created_at=109 WHERE seq=3",
        "UPDATE events SET created_at=121 WHERE seq=3",
        "UPDATE events SET created_at=109 WHERE seq=2",
        "UPDATE events SET projection_json=json_set(projection_json,'$.attemptSeq',1) WHERE seq=1",
        "UPDATE events SET projection_json=json_set(projection_json,'$.dispatchId','other') WHERE seq=2",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskState','completed') WHERE seq=2",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','other') WHERE seq=3",
        "UPDATE events SET projection_json=json_set(projection_json,'$.state','completed') WHERE seq=3",
        "UPDATE events SET projection_json='{' WHERE seq=3",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE seq=2",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE seq=3",
        "UPDATE grants SET parent_grant_id='other'",
        "INSERT INTO effects VALUES('d','unknown')",
        "UPDATE dispatches SET slot_held=1 WHERE id='d'",
        "UPDATE dispatches SET fenced_at=110 WHERE id='d'",
        "UPDATE dispatches SET state='stopping' WHERE id='old-1'",
    ] {
        let f = Fixture::new(2, "failed");
        f.settle("failed");
        f.retry(110);
        assert_eq!(f.result(), Some(("queued", "pending")));
        f.db.execute(mutation, []).unwrap();
        assert_eq!(f.result(), None, "{mutation}");
    }
}

#[test]
fn r2819_confirmed_actor_outcomes_need_an_explicit_retry() {
    for (kind, outcome) in [
        ("dispatch.interrupted", "cancelled"),
        ("dispatch.auth_required", "failed"),
        ("dispatch.failed", "failed"),
        ("dispatch.exited_without_done", "failed"),
    ] {
        let f = Fixture::new(1, outcome);
        f.event(
            "d",
            kind,
            1,
            110,
            json!({
                "dispatchId":"d","taskId":"child","outcome":outcome,"stopReason":"private",
                "failureReason":"private","confirmedExited":true,"fullyPreserved":true
            }),
        );
        assert_eq!(f.result(), None);
        f.retry(111);
        assert_eq!(f.result(), Some(("queued", "pending")));
        f.db.execute("UPDATE events SET projection_json=json_set(projection_json,'$.confirmedExited',json('false')) WHERE seq=2",[]).unwrap();
        assert_eq!(f.result(), None);
    }
}

#[test]
fn r2819_automatic_retry_circuit_and_permanent_start_failure_use_the_dispatch_rule() {
    for (streak, reason, expected) in [
        (1, "temporary", "ready"),
        (2, "temporary", "ready"),
        (3, "temporary", "circuit_broken"),
        (4, "temporary", "circuit_broken"),
        (1, "orch.error.invalidRepoRoot", "failed"),
        (3, "orch.error.unsupportedAgent", "failed"),
    ] {
        assert_eq!(start_failure_state(reason, streak), expected);
        let f = Fixture::new(streak, "failed");
        let kind = if expected == "circuit_broken" {
            "task.circuit_broken"
        } else {
            "task.start_failed"
        };
        f.event(
            "child",
            kind,
            streak,
            110,
            json!({
                "taskId":"child","dispatchId":"d","streak":streak,"reason":reason
            }),
        );
        if expected != "ready" {
            assert_eq!(f.result(), None);
            f.retry(111);
        }
        assert_eq!(f.result(), Some(("queued", "pending")));
        f.db.execute("UPDATE events SET revision=revision+1 WHERE seq=2", [])
            .unwrap();
        assert_eq!(f.result(), None);
    }
}
