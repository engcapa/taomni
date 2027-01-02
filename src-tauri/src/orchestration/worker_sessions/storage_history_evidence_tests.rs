//! Real local v40 receipt guards and audit history; no storage provider,
//! account, credentials, data transfer, or external service.
use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};

const STORAGE: [Scope; 5] = [
    Scope::ObjectSize,
    Scope::ObjectVerify,
    Scope::ObjectList,
    Scope::ObjectFields,
    Scope::ObjectPaths,
];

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
                    objective: "metadata history".into(),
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
                    title: "metadata".into(),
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

    // Each operation begins on the actual permitted v40 worker plan and
    // active dispatch. Older attempts remain factual historical records.
    fn open(
        &mut self,
        scope: Scope,
        phase: &str,
        updated: i64,
        expires: i64,
        audited: bool,
    ) -> String {
        self.issued += 1;
        let id = format!("operation-{}", self.issued);
        let dispatch = format!("dispatch-{}", self.issued);
        let c = &self.store.conn;
        c.execute(
            "UPDATE dispatches SET state='fenced',slot_held=0,fenced_at=?1
           WHERE task_id=?2 AND state='active'",
            params![self.started, self.task],
        )
        .unwrap();
        c.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,
                   state,submission,slot_held,created_at)
           VALUES(?1,?2,?3,'Codex','local','fixture','grant','active','accepted',1,?4)",
           params![dispatch,self.task,self.issued,self.started-1]).unwrap();
        c.execute(
            "UPDATE tasks SET state='running',active_dispatch_id=?1,attempt_count=?2
                   WHERE id=?3",
            params![dispatch, self.issued, self.task],
        )
        .unwrap();
        c.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
                   ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![format!("worker.session.plan.v1.{}",self.task),
            json!({"generation":"g","run":self.run,"agent":"Codex","action":scope.action()}).to_string(),self.started-1]).unwrap();
        c.execute("INSERT INTO worker_session_receipts(operation_id,generation,task_id,dispatch_id,epoch,action,
                   target_digest,state,started_at,updated_at,expires_at)
                   VALUES(?1,'g',?2,?3,1,?4,?5,'reading',?6,?6,?7)",
            params![id,self.task,dispatch,scope.action(),"a".repeat(64),self.started,expires]).unwrap();
        if phase == "consumed" {
            c.execute("UPDATE worker_session_receipts SET state='ready',updated_at=?1 WHERE operation_id=?2",params![updated,id]).unwrap();
        }
        if phase != "reading" {
            c.execute(
                "UPDATE worker_session_receipts SET state=?1,updated_at=?2 WHERE operation_id=?3",
                params![phase, updated, id],
            )
            .unwrap();
        }
        if audited {
            self.audit(
                &id,
                "desktop:main",
                scope.policy(),
                "confirmed",
                phase,
                self.started,
            );
        }
        id
    }

    fn add(&mut self, scope: Scope, phase: &str, audited: bool) -> String {
        let start = self.started;
        self.open(
            scope,
            phase,
            if phase == "reading" { start } else { start + 5 },
            start + 90_000,
            audited,
        )
    }

    fn audit(&self, id: &str, actor: &str, policy: &str, decision: &str, result: &str, at: i64) {
        self.store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
              VALUES(?1,?2,?3,?4,?5,?6)",
                params![id, actor, policy, decision, result, at],
            )
            .unwrap();
    }

    fn page(&self) -> Result<Vec<Value>> {
        super::super::storage_history(&self.store, &self.task)
    }

    fn changes(&self) -> i64 {
        self.store
            .conn
            .query_row("SELECT total_changes()", [], |r| r.get(0))
            .unwrap()
    }

    fn fault(&self, edit: impl FnOnce()) {
        let wrote = self.changes();
        let before = self.page().unwrap();
        assert_eq!(self.changes(), wrote);
        self.store.conn.execute_batch("SAVEPOINT damaged").unwrap();
        edit();
        let wrote = self.changes();
        assert!(
            self.page().is_err(),
            "contradictory active storage row must not produce a partial page"
        );
        assert_eq!(
            self.changes(),
            wrote,
            "history denial must remain read only"
        );
        self.store
            .conn
            .execute_batch("ROLLBACK TO damaged; RELEASE damaged")
            .unwrap();
        assert_eq!(self.page().unwrap(), before);
    }
}

#[test]
fn r2956_storage_history_checks_each_of_the_five_existing_actions_without_disclosing_proof() {
    let mut f = Fixture::new();
    let mut expected = Vec::new();
    for scope in STORAGE {
        for phase in ["reading", "cancelling", "ready"] {
            expected.push((f.add(scope, phase, true), phase));
        }
    }
    // Previously stored terminal history does not imply a live decision.
    expected.push((f.add(Scope::ObjectSize, "consumed", false), "consumed"));
    expected.push((f.add(Scope::ObjectPaths, "revoked", false), "revoked"));
    expected.push((f.add(Scope::ObjectList, "failed", false), "failed"));
    let other = f.add(Scope::SshTree, "reading", false);
    let page = f.page().unwrap();
    assert_eq!(page.len(), expected.len());
    for (id, phase) in expected {
        let row = page.iter().find(|row| row["operationId"] == id).unwrap();
        assert_eq!(row["state"], phase);
        assert_eq!(row.as_object().unwrap().len(), 6);
        assert_eq!(row["startedAtMs"], f.started);
        assert_eq!(row["expiresAtMs"], f.started + 90_000);
        let encoded = row.to_string();
        for secret in ["worker.session.", "target", "approval", &"a".repeat(64)] {
            assert!(!encoded.contains(secret));
        }
    }
    let unrelated =
        super::super::matching_history(&f.store, &f.task, [Scope::SshTree.action()]).unwrap();
    assert_eq!(unrelated[0]["operationId"], other);
    assert_eq!(unrelated[0]["state"], "reading");
}

#[test]
fn r2957_storage_history_requires_the_complete_original_human_approval_at_all_active_stages() {
    for scope in STORAGE {
        for phase in ["reading", "cancelling", "ready"] {
            let mut f = Fixture::new();
            let previous = f.add(Scope::ObjectVerify, "consumed", false);
            let id = f.add(scope, phase, true);
            assert!(
                f.page()
                    .unwrap()
                    .iter()
                    .any(|r| r["operationId"] == id && r["state"] == phase)
            );
            f.fault(|| {
                f.audit(
                    &id,
                    "desktop:main",
                    scope.policy(),
                    "confirmed",
                    phase,
                    f.started,
                )
            });
            f.fault(|| {
                f.audit(
                    &id,
                    "worker:other",
                    "foreign-policy",
                    "confirmed",
                    "reading",
                    f.started,
                )
            });
            for bad in [
                "DELETE FROM audit_log WHERE operation_id=?1",
                "UPDATE audit_log SET actor='worker:wrong' WHERE operation_id=?1",
                "UPDATE audit_log SET policy='worker.session.sftp.verify.v1' WHERE operation_id=?1",
                "UPDATE audit_log SET decision='revoked' WHERE operation_id=?1",
                "UPDATE audit_log SET result='consumed' WHERE operation_id=?1",
                "UPDATE audit_log SET created_at=created_at+1 WHERE operation_id=?1",
            ] {
                f.fault(|| assert_eq!(f.store.conn.execute(bad, [&id]).unwrap(), 1));
            }
            let wrong_phase = if phase == "reading" {
                "ready"
            } else {
                "reading"
            };
            f.fault(|| {
                assert_eq!(
                    f.store
                        .conn
                        .execute(
                            "UPDATE audit_log SET result=?1 WHERE operation_id=?2",
                            params![wrong_phase, id]
                        )
                        .unwrap(),
                    1
                )
            });
            // Replacing one storage policy with another cannot authorize
            // an otherwise byte-identical operation in the shared endpoint.
            let wrong = if scope == Scope::ObjectPaths {
                Scope::ObjectSize
            } else {
                Scope::ObjectPaths
            };
            f.fault(|| {
                assert_eq!(
                    f.store
                        .conn
                        .execute(
                            "UPDATE audit_log SET policy=?1 WHERE operation_id=?2",
                            params![wrong.policy(), id]
                        )
                        .unwrap(),
                    1
                )
            });
            assert!(
                f.page()
                    .unwrap()
                    .iter()
                    .any(|r| r["operationId"] == previous && r["state"] == "consumed")
            );
        }
    }
}

#[test]
fn r2958_storage_history_respects_real_worker_guards_and_truthful_elapsed_cancellation() {
    let mut f = Fixture::new();
    let start = f.started;
    let ready = f.open(Scope::ObjectPaths, "ready", start + 10, start + 100, true);
    let late = f.open(
        Scope::ObjectList,
        "cancelling",
        start + 200,
        start + 100,
        true,
    );
    let elapsed = f.open(Scope::ObjectSize, "reading", start, start + 100, true);
    // A past deadline does not erase history, or grant current access.
    let page = f.page().unwrap();
    for (id, phase) in [
        (&ready, "ready"),
        (&late, "cancelling"),
        (&elapsed, "reading"),
    ] {
        assert!(
            page.iter()
                .any(|r| r["operationId"] == *id && r["state"] == phase)
        );
    }
    for (id, updated, expires) in [
        (&ready, start + 100, start + 100), // ready at expiry impossible
        (&ready, start - 1, start + 100),
        (&ready, start + 200, start + 90_001), // unbounded deadline
        (&late, start - 1, start + 100),
        (&late, start + 10_000, start + 100), // future cancellation evidence
        (&elapsed, start + 1, start + 100),   // unrecorded reading transition
    ] {
        let c = &f.store.conn;
        // The production immutable receipt is never updated to a broken
        // state. Prove its own guard before testing a damaged projection.
        let err=c.execute("UPDATE main.worker_session_receipts SET updated_at=?1,expires_at=?2 WHERE operation_id=?3",
            params![updated,expires,id]).unwrap_err();
        assert_eq!(err.to_string(), "stale worker session");
        f.fault(||{
            c.execute_batch("CREATE TEMP TABLE worker_session_receipts AS SELECT * FROM main.worker_session_receipts;").unwrap();
            assert_eq!(f.page().unwrap(),page);
            assert_eq!(c.execute("UPDATE temp.worker_session_receipts SET updated_at=?1,expires_at=?2 WHERE operation_id=?3",
                params![updated,expires,id]).unwrap(),1);
        });
    }
}
