//! Exercise the actual history page and real SQLite receipt schema with
//! synthetic local records. No connection, authenticator or public text.
use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};

struct Fixture {
    store: OrchestrationStore,
    run: String,
    task: String,
    started: i64,
    issued: usize,
}

impl Fixture {
    fn new() -> Self {
        let mut store = OrchestrationStore::open_in_memory("g").unwrap();
        let started = now_ms() - 1_000;
        let run = store
            .create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "history evidence".into(),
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

    fn add(&mut self, scope: Scope, state: &str, phase: Option<&str>) -> String {
        self.open(scope, state, phase, self.started + 90_000)
    }

    fn open(&mut self, scope: Scope, state: &str, phase: Option<&str>, expires: i64) -> String {
        self.issued += 1;
        let id = format!("operation-{}", self.issued);
        let dispatch = format!("dispatch-{}", self.issued);
        // Match the actual v40 insert guard. Start each fixture as an
        // active worker with its exact persisted plan. Previous attempts
        // are fenced, but remain available as historical receipts.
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
            params![dispatch,self.task,self.issued as i64,self.started-1]).unwrap();
        c.execute(
            "UPDATE tasks SET state='running',active_dispatch_id=?1,attempt_count=?2
                   WHERE id=?3",
            params![dispatch, self.issued as i64, self.task],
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
        if state == "consumed" {
            c.execute(
                "UPDATE worker_session_receipts SET state='ready' WHERE operation_id=?1",
                [&id],
            )
            .unwrap();
        }
        if state != "reading" {
            c.execute(
                "UPDATE worker_session_receipts SET state=?1 WHERE operation_id=?2",
                params![state, id],
            )
            .unwrap();
        }
        if let Some(phase) = phase {
            self.original(&id, scope, phase);
        }
        id
    }

    fn original(&self, id: &str, scope: Scope, phase: &str) {
        self.audit(
            id,
            "desktop:main",
            scope.policy(),
            "confirmed",
            phase,
            self.started,
        );
    }

    fn second(&self, id: &str, scope: Scope, decision: &str) {
        let policy = match scope {
            Scope::SshRevision => MFA,
            Scope::SftpPublicText => TEXT,
            _ => unreachable!(),
        };
        self.audit(
            &format!("{policy}.{id}"),
            "desktop:main",
            policy,
            decision,
            &"a".repeat(64),
            self.started + 1,
        );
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
        super::super::remote_history(&self.store, &self.task)
    }

    fn with_fault(&self, mutation: impl FnOnce()) {
        self.store
            .conn
            .execute_batch("SAVEPOINT broken_read")
            .unwrap();
        mutation();
        assert!(
            self.page().is_err(),
            "a contradictory reading row cannot become a partial successful page"
        );
        self.store
            .conn
            .execute_batch("ROLLBACK TO broken_read; RELEASE broken_read")
            .unwrap();
        assert!(
            self.page().is_ok(),
            "the original page must still be recoverable"
        );
    }
}

#[test]
fn r2901_remote_history_preserves_only_the_actual_ssh_and_sftp_reading_phases() {
    let mut f = Fixture::new();
    let mut expected = Vec::new();
    for (scope, phase, second) in [
        (Scope::SshRevision, "reading", None),
        (Scope::SshRevision, "awaitingAuthentication", None),
        (Scope::SshRevision, "authenticating", Some("approved")),
        (Scope::SshRevision, "reading", Some("consumed")),
        (Scope::SftpPublicText, "reading", None),
        (Scope::SftpPublicText, "awaitingText", None),
        (Scope::SftpPublicText, "checkingText", Some("approved")),
    ] {
        let id = f.add(scope, "reading", Some(phase));
        if let Some(decision) = second {
            f.second(&id, scope, decision);
        }
        expected.push((id, phase));
    }
    // Existing terminal and non-phase-sensitive remote records stay facts
    // even when their original audit is absent, as in legacy history.
    for (scope, state) in [
        (Scope::SshRevision, "consumed"),
        (Scope::SftpPublicText, "revoked"),
        (Scope::SshTree, "reading"),
        (Scope::SftpVerify, "failed"),
    ] {
        expected.push((f.add(scope, state, None), state));
    }
    let page = f.page().unwrap();
    assert_eq!(page.len(), expected.len());
    for (row, (id, state)) in page.iter().zip(expected.iter().rev()) {
        assert_eq!(row["operationId"], *id);
        assert_eq!(row["state"], *state);
        assert_eq!(row["startedAtMs"], f.started);
        assert_eq!(row["expiresAtMs"], f.started + 90_000);
        assert_eq!(row.as_object().unwrap().len(), 6);
        let raw = row.to_string();
        for hidden in ["target", MFA, TEXT, &"a".repeat(64)] {
            assert!(!raw.contains(hidden));
        }
    }
}

#[test]
fn r2901_remote_history_counts_all_original_rows_not_just_matching_phase_candidates() {
    for (scope, phase, wrong) in [
        (Scope::SshRevision, "awaitingAuthentication", "awaitingText"),
        (Scope::SftpPublicText, "awaitingText", "authenticating"),
    ] {
        let mut f = Fixture::new();
        let independent = f.add(Scope::SshTree, "reading", None);
        let id = f.add(scope, "reading", Some(phase));
        assert_eq!(f.page().unwrap()[0]["state"], phase);
        f.with_fault(|| f.original(&id, scope, phase));
        f.with_fault(|| {
            f.audit(
                &id,
                "worker:other",
                "foreign-policy",
                "confirmed",
                "reading",
                f.started,
            )
        });
        f.with_fault(|| {
            f.store
                .conn
                .execute(
                    "UPDATE audit_log SET result=?1 WHERE operation_id=?2",
                    params![wrong, id],
                )
                .unwrap();
        });
        for mutation in [
            "DELETE FROM audit_log WHERE operation_id=?1",
            "UPDATE audit_log SET actor='worker:wrong' WHERE operation_id=?1",
            "UPDATE audit_log SET policy='foreign-policy' WHERE operation_id=?1",
            "UPDATE audit_log SET decision='revoked' WHERE operation_id=?1",
            "UPDATE audit_log SET created_at=created_at+1 WHERE operation_id=?1",
            "UPDATE audit_log SET result='ready' WHERE operation_id=?1",
        ] {
            f.with_fault(|| {
                assert_eq!(f.store.conn.execute(mutation, [&id]).unwrap(), 1);
            });
        }
        let other =
            super::super::matching_history(&f.store, &f.task, [Scope::SshTree.action()]).unwrap();
        assert_eq!(other[0]["operationId"], independent);
        assert_eq!(f.page().unwrap().len(), 2);
    }
}

#[test]
fn r2901_remote_history_never_replaces_a_missing_or_mixed_second_decision_with_reading() {
    for (scope, phase, policy, alternate) in [
        (Scope::SshRevision, "authenticating", MFA, TEXT),
        (Scope::SftpPublicText, "checkingText", TEXT, MFA),
    ] {
        let mut f = Fixture::new();
        let id = f.add(scope, "reading", Some(phase));
        let sibling = format!("{policy}.{id}");
        assert!(f.page().is_err());
        f.second(&id, scope, "approved");
        assert_eq!(f.page().unwrap()[0]["state"], phase);
        f.with_fault(|| f.second(&id, scope, "approved"));
        f.with_fault(|| {
            f.audit(
                &format!("{alternate}.{id}"),
                "desktop:main",
                alternate,
                "approved",
                &"a".repeat(64),
                f.started + 1,
            )
        });
        for mutation in [
            "DELETE FROM audit_log WHERE operation_id=?1",
            "UPDATE audit_log SET actor='worker:wrong' WHERE operation_id=?1",
            "UPDATE audit_log SET policy='unrelated' WHERE operation_id=?1",
            "UPDATE audit_log SET decision='consumed' WHERE operation_id=?1",
            "UPDATE audit_log SET decision='revoked' WHERE operation_id=?1",
            "UPDATE audit_log SET result='missing-checksum' WHERE operation_id=?1",
            "UPDATE audit_log SET result=upper(result) WHERE operation_id=?1",
            "UPDATE audit_log SET result=substr(result,1,1)||char(0)||substr(result,3) WHERE operation_id=?1",
            "UPDATE audit_log SET created_at=created_at+0.5 WHERE operation_id=?1",
            "UPDATE audit_log SET created_at=created_at+45000 WHERE operation_id=?1",
            "UPDATE audit_log SET created_at=created_at-2 WHERE operation_id=?1",
            "UPDATE audit_log SET created_at=created_at+90000 WHERE operation_id=?1",
        ] {
            f.with_fault(|| {
                assert_eq!(f.store.conn.execute(mutation, [&sibling]).unwrap(), 1);
            });
        }
        let pending = if scope == Scope::SshRevision {
            "awaitingAuthentication"
        } else {
            "awaitingText"
        };
        f.with_fault(|| {
            f.store
                .conn
                .execute(
                    "UPDATE audit_log SET result=?1 WHERE operation_id=?2",
                    params![pending, id],
                )
                .unwrap();
        });
        if scope == Scope::SshRevision {
            // Original first proof is now actually consumed and the
            // operation is back in reading. No new MFA is inferred.
            f.store
                .conn
                .execute(
                    "UPDATE audit_log SET decision='consumed' WHERE operation_id=?1",
                    [&sibling],
                )
                .unwrap();
            f.store
                .conn
                .execute(
                    "UPDATE audit_log SET result='reading' WHERE operation_id=?1",
                    [&id],
                )
                .unwrap();
            assert_eq!(f.page().unwrap()[0]["state"], "reading");
            f.with_fault(|| {
                f.store
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='approved' WHERE operation_id=?1",
                        [&sibling],
                    )
                    .unwrap();
            });
        }
    }
}

#[test]
fn r2901_remote_history_refuses_impossible_reading_intervals_without_filtering_the_page() {
    for (updated, expires) in [
        (-1, 90_000),
        (1, 1),
        (90_000, 90_000),
        (0, 90_001),
        (45_000, 90_000),
    ] {
        for scope in [Scope::SshRevision, Scope::SftpPublicText] {
            let mut f = Fixture::new();
            let start = f.started;
            let id = f.add(scope, "reading", Some("reading"));
            let c = &f.store.conn;
            // Verify the real v40 guard, never disable it or alter the
            // historical row. Simulate damaged projected evidence only.
            let rejected = c
                .execute(
                    "UPDATE main.worker_session_receipts SET updated_at=?1,expires_at=?2
                WHERE operation_id=?3",
                    params![start + updated, start + expires, id],
                )
                .unwrap_err();
            assert_eq!(rejected.to_string(), "stale worker session");
            assert!(f.page().is_ok());
            c.execute_batch(
                "SAVEPOINT damaged_view; CREATE TEMP TABLE worker_session_receipts AS
                SELECT * FROM main.worker_session_receipts;",
            )
            .unwrap();
            assert!(f.page().is_ok());
            assert_eq!(c.execute("UPDATE temp.worker_session_receipts SET updated_at=?1,expires_at=?2 WHERE operation_id=?3",
                params![start+updated,start+expires,id]).unwrap(),1);
            assert!(f.page().is_err(), "{updated} {expires}");
            c.execute_batch("ROLLBACK TO damaged_view; RELEASE damaged_view")
                .unwrap();
            assert!(f.page().is_ok());
        }
    }
    // An elapsed but internally consistent reading remains a historical
    // fact. It does not revive its expired live deadline.
    let mut f = Fixture::new();
    let id = f.open(
        Scope::SshRevision,
        "reading",
        Some("reading"),
        f.started + 1,
    );
    assert_eq!(f.page().unwrap()[0]["operationId"], id);
    assert_eq!(f.page().unwrap()[0]["expiresAtMs"], f.started + 1);
}
