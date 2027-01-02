//! Disposable v40 worker-session opening and history guards. No compiler,
//! debugger, source file, process, live status object, credential or claim.
use super::*;
use crate::orchestration::{
    contract::{CreateRunParams, CreateTaskParams},
    worker_sessions::{SSH_TREE, workspace::DEBUG},
};

const POLICIES: [&str; 2] = ["worker.debug.c-step.v1", "worker.debug.c-steps.v1"];

struct Fixture {
    store: OrchestrationStore,
    run: String,
    task: String,
    started: i64,
    issued: i64,
}

impl Fixture {
    fn new() -> Self {
        let mut store = OrchestrationStore::open_in_memory("g").unwrap();
        let started = now_ms() - 2_000;
        let run = store
            .create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "debug history".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                started - 20,
            )
            .unwrap()
            .0;
        let task = store
            .create_task(
                &CreateTaskParams {
                    run_id: run.clone(),
                    title: "debug metadata".into(),
                    agent_id: "Codex".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    branch: None,
                    spec: json!({"planOnly":false}),
                    requested_scope: vec!["worktree:read".into()],
                },
                started - 10,
            )
            .unwrap()
            .0;
        Self {
            store,
            run,
            task,
            started,
            issued: 0,
        }
    }

    fn open(
        &mut self,
        action: &str,
        policy: Option<&str>,
        phase: &str,
        updated: i64,
        expires: i64,
    ) -> String {
        self.issued += 1;
        let id = format!("debug-{}", self.issued);
        let dispatch = format!("dispatch-{}", self.issued);
        let c = &self.store.conn;
        c.execute("UPDATE dispatches SET state='fenced',slot_held=0,fenced_at=?1 WHERE task_id=?2 AND state='active'",
            params![self.started,self.task]).unwrap();
        c.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,submission,slot_held,created_at)
               VALUES(?1,?2,?3,'Codex','local','fixture','grant','active','accepted',1,?4)",
            params![dispatch,self.task,self.issued,self.started-1]).unwrap();
        c.execute(
            "UPDATE tasks SET state='running',active_dispatch_id=?1,attempt_count=?2 WHERE id=?3",
            params![dispatch, self.issued, self.task],
        )
        .unwrap();
        c.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
               ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![format!("worker.session.plan.v1.{}",self.task),json!({"generation":"g","run":self.run,"agent":"Codex","action":action}).to_string(),self.started-1]).unwrap();
        c.execute("INSERT INTO worker_session_receipts(operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,state,started_at,updated_at,expires_at)
                 VALUES(?1,'g',?2,?3,1,?4,?5,'reading',?6,?6,?7)",
            params![id,self.task,dispatch,action,"a".repeat(64),self.started,expires]).unwrap();
        if let Some(policy) = policy {
            c.execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main',?2,'confirmed','reading',?3)",
                params![id, policy, self.started],
            )
            .unwrap();
        }
        // Actual Operation::event shape intentionally contains no single-
        // or multi-step mode, source, selected variable or result.
        let event = |state: &str, at: i64| {
            self.store
                .append_event(
                    Some(&self.run),
                    &dispatch,
                    1,
                    "domain.session.operation",
                    &json!({"operationId":id,"state":state,"action":action}),
                    at,
                )
                .unwrap();
        };
        event("reading", self.started);
        let transition = |state: &str| {
            c.execute(
                "UPDATE worker_session_receipts SET state=?1,updated_at=?2 WHERE operation_id=?3",
                params![state, updated, id],
            )
            .unwrap();
            c.execute(
                "UPDATE audit_log SET result=?1 WHERE operation_id=?2",
                params![state, id],
            )
            .unwrap();
            event(state, updated);
        };
        if phase == "consumed" {
            transition("ready");
        }
        if phase != "reading" {
            transition(phase);
        }
        id
    }

    fn add(&mut self, policy: Option<&str>, phase: &str) -> String {
        let start = self.started;
        self.open(
            DEBUG,
            policy,
            phase,
            if phase == "reading" { start } else { start + 5 },
            start + 90_000,
        )
    }

    fn page(&self) -> Result<Vec<Value>> {
        super::super::matching_history(&self.store, &self.task, [DEBUG])
    }
    fn changes(&self) -> i64 {
        self.store
            .conn
            .query_row("SELECT total_changes()", [], |r| r.get(0))
            .unwrap()
    }

    fn fault(&self, sql: &str, id: &str) {
        let before = self.page().unwrap();
        self.store.conn.execute_batch("SAVEPOINT damaged").unwrap();
        self.store.conn.execute(sql, [id]).unwrap();
        let writes = self.changes();
        assert!(
            self.page().is_err(),
            "{sql} must deny the whole selected page"
        );
        assert_eq!(self.changes(), writes);
        self.store
            .conn
            .execute_batch("ROLLBACK TO damaged; RELEASE damaged")
            .unwrap();
        assert_eq!(self.page().unwrap(), before);
    }
}

#[test]
fn r3006_debug_history_accepts_both_real_master_policies_without_inferring_mode_or_authority() {
    let mut f = Fixture::new();
    let mut expected = Vec::new();
    for policy in POLICIES {
        for phase in ["reading", "ready", "cancelling"] {
            expected.push((f.add(Some(policy), phase), phase));
        }
    }
    let writes = f.changes();
    let page = f.page().unwrap();
    assert_eq!(page.len(), expected.len());
    for (id, phase) in expected {
        let row = page.iter().find(|row| row["operationId"] == id).unwrap();
        assert_eq!(row["state"], phase);
        assert_eq!(row.as_object().unwrap().len(), 6);
        let encoded = row.to_string();
        for private in [
            "worker.debug.",
            "view",
            "debugSteps",
            "targetDigest",
            "variable",
            "sample",
            &"a".repeat(64),
        ] {
            assert!(!encoded.contains(private));
        }
    }
    assert_eq!(f.changes(), writes);
    // Event content may prove recorded action/state, never single vs
    // series. There is no live Operation object in this history fixture.
    let count: i64 = f
        .store
        .conn
        .query_row(
            "SELECT count(*) FROM events WHERE json_extract(projection_json,'$.view') IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn r3007_debug_history_denies_missing_duplicate_wrong_or_revoked_master_at_each_active_phase() {
    for policy in POLICIES {
        for phase in ["reading", "cancelling", "ready"] {
            let mut f = Fixture::new();
            f.add(None, "consumed");
            let id = f.add(Some(policy), phase);
            for sql in [
                "DELETE FROM audit_log WHERE operation_id=?1",
                "UPDATE audit_log SET actor='foreign' WHERE operation_id=?1",
                "UPDATE audit_log SET decision='revoked' WHERE operation_id=?1",
                "UPDATE audit_log SET result='revoked' WHERE operation_id=?1",
                "UPDATE audit_log SET created_at=created_at+1 WHERE operation_id=?1",
                "UPDATE audit_log SET policy='worker.language.definition.v1' WHERE operation_id=?1",
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) SELECT operation_id,'foreign','worker.language.definition.v1','revoked','failed',created_at FROM audit_log WHERE operation_id=?1",
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) SELECT operation_id,actor,CASE WHEN policy='worker.debug.c-step.v1' THEN 'worker.debug.c-steps.v1' ELSE 'worker.debug.c-step.v1' END,decision,result,created_at FROM audit_log WHERE operation_id=?1",
            ] {
                f.fault(sql, &id);
            }
        }
    }
}

#[test]
fn r3008_debug_history_rejects_invalid_phase_time_but_reads_truthful_elapsed_and_late_cancel() {
    for phase in ["reading", "ready", "cancelling"] {
        let mut f = Fixture::new();
        let start = f.started;
        let updated = match phase {
            "reading" => start,
            "ready" => start + 5,
            _ => start + 1_001,
        };
        let id = f.open(DEBUG, Some(POLICIES[0]), phase, updated, start + 1_000);
        assert_eq!(f.page().unwrap()[0]["state"], phase);
        let c = &f.store.conn;
        assert!(
            c.execute(
                "UPDATE worker_session_receipts SET expires_at=expires_at+1 WHERE operation_id=?1",
                [&id]
            )
            .is_err()
        );
        // Corrupt only a temporary projection after asserting the actual
        // v40 immutable guard; never remove or weaken production triggers.
        c.execute_batch("CREATE TEMP TABLE worker_session_receipts AS SELECT rowid AS rowid,* FROM main.worker_session_receipts").unwrap();
        f.fault(
            "UPDATE worker_session_receipts SET expires_at=started_at+90001 WHERE operation_id=?1",
            &id,
        );
        f.fault(
            "UPDATE worker_session_receipts SET expires_at=started_at WHERE operation_id=?1",
            &id,
        );
        f.fault(
            "UPDATE worker_session_receipts SET updated_at=started_at-1 WHERE operation_id=?1",
            &id,
        );
        f.fault("UPDATE worker_session_receipts SET updated_at=started_at+86400000 WHERE operation_id=?1",&id);
        if phase == "reading" {
            f.fault(
                "UPDATE worker_session_receipts SET updated_at=started_at+1 WHERE operation_id=?1",
                &id,
            );
        }
        if phase == "ready" {
            f.fault(
                "UPDATE worker_session_receipts SET updated_at=expires_at WHERE operation_id=?1",
                &id,
            );
        }
        c.execute_batch("DROP TABLE temp.worker_session_receipts")
            .unwrap();
        assert_eq!(f.page().unwrap()[0]["state"], phase);
    }
}

#[test]
fn r3009_debug_history_keeps_old_terminal_and_unrelated_action_readback() {
    let mut f = Fixture::new();
    let mut expected = Vec::new();
    for phase in [
        "consumed",
        "revoked",
        "cancelled",
        "failed",
        "expired",
        "interrupted",
        "unconfirmed",
    ] {
        expected.push((f.add(None, phase), phase));
    }
    let debug = f.add(Some(POLICIES[1]), "reading");
    let start = f.started;
    let other = f.open(SSH_TREE, None, "reading", start, start + 90_000);
    let page = f.page().unwrap();
    assert_eq!(page.len(), expected.len() + 1);
    for (id, phase) in expected {
        assert!(
            page.iter()
                .any(|row| row["operationId"] == id && row["state"] == phase)
        );
    }
    let unaffected = super::super::matching_history(&f.store, &f.task, [DEBUG, SSH_TREE]).unwrap();
    assert_eq!(unaffected.len(), page.len() + 1);
    assert!(
        unaffected
            .iter()
            .any(|row| row["operationId"] == other && row["state"] == "reading")
    );
    f.fault("DELETE FROM audit_log WHERE operation_id=?1", &debug);
}

#[test]
fn r3010_debug_history_checks_selected_page_not_unbounded_older_attempts() {
    let mut f = Fixture::new();
    let older = f.add(Some(POLICIES[0]), "reading");
    let mut newest = String::new();
    for _ in 0..20 {
        newest = f.add(Some(POLICIES[1]), "ready");
    }
    f.store
        .conn
        .execute("DELETE FROM audit_log WHERE operation_id=?1", [&older])
        .unwrap();
    let page = f.page().unwrap();
    assert_eq!(page.len(), 20);
    assert!(!page.iter().any(|row| row["operationId"] == older));
    f.fault("DELETE FROM audit_log WHERE operation_id=?1", &newest);
}
