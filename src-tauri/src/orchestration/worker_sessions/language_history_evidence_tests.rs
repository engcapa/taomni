//! Local durable history witnesses only. No clangd, compiler, debugger,
//! selected source, external service or result authority is exercised.
use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};

#[derive(Clone, Copy)]
struct Mode {
    scope: Scope,
    recipe: &'static str,
    policy: &'static str,
    view: Option<&'static str>,
}
const MODES: [Mode; 8] = [
    Mode {
        scope: Scope::Definition,
        recipe: "cpp-definition",
        policy: "worker.language.definition.v1",
        view: None,
    },
    Mode {
        scope: Scope::References,
        recipe: "cpp-references",
        policy: "worker.language.references.v1",
        view: None,
    },
    Mode {
        scope: Scope::Rename,
        recipe: "cpp-rename-preview",
        policy: "worker.language.rename.v1",
        view: None,
    },
    Mode {
        scope: Scope::Definition,
        recipe: "cpp-definition",
        policy: "worker.language.header.definition.v1",
        view: Some("publicHeader"),
    },
    Mode {
        scope: Scope::References,
        recipe: "cpp-references",
        policy: "worker.language.header.references.v1",
        view: Some("publicHeader"),
    },
    Mode {
        scope: Scope::Definition,
        recipe: "cpp-definition",
        policy: "worker.language.headers.definition.v1",
        view: Some("publicHeaders"),
    },
    Mode {
        scope: Scope::References,
        recipe: "cpp-references",
        policy: "worker.language.headers.references.v1",
        view: Some("publicHeaders"),
    },
    Mode {
        scope: Scope::Rename,
        recipe: "cpp-rename-preview",
        policy: "worker.language.headers.rename-preview.v1",
        view: Some("publicRename"),
    },
];
const BUILD: Mode = Mode {
    scope: Scope::Build,
    recipe: "python-bytecode",
    policy: "worker.workspace.build.v1",
    view: None,
};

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
                    objective: "language history".into(),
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
                    title: "language metadata".into(),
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

    fn open(&mut self, mode: Mode, phase: &str, updated: i64, expires: i64) -> String {
        self.issued += 1;
        let id = format!("op-{}", self.issued);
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
              params![format!("worker.session.plan.v1.{}",self.task),json!({"generation":"g","run":self.run,"agent":"Codex","action":mode.scope.action()}).to_string(),self.started-1]).unwrap();
        // Exact production-compatible v40 opening and v32 job guard.
        c.execute("INSERT INTO worker_session_receipts(operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,state,started_at,updated_at,expires_at)
                   VALUES(?1,'g',?2,?3,1,?4,?5,'reading',?6,?6,?7)",
            params![id,self.task,dispatch,mode.scope.action(),"a".repeat(64),self.started,expires]).unwrap();
        c.execute(
            "INSERT INTO workspace_jobs(operation_id,recipe) VALUES(?1,?2)",
            params![id, mode.recipe],
        )
        .unwrap();
        c.execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 VALUES(?1,'desktop:main',?2,'confirmed','reading',?3)",
            params![id, mode.policy, self.started],
        )
        .unwrap();
        let event = |state: &str, at: i64| {
            let mut body = json!({"operationId":id,"state":state,"action":mode.scope.action()});
            if let Some(view) = mode.view {
                body["view"] = json!(view);
            }
            self.store
                .append_event(
                    Some(&self.run),
                    &dispatch,
                    1,
                    "domain.session.operation",
                    &body,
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
        if matches!(phase, "ready" | "consumed") {
            transition("ready");
            c.execute(
                "UPDATE workspace_jobs SET exit_code=0 WHERE operation_id=?1",
                [&id],
            )
            .unwrap();
            if phase == "consumed" {
                transition("consumed");
            }
        } else if phase != "reading" {
            transition(phase);
        }
        id
    }

    fn add(&mut self, mode: Mode, phase: &str) -> String {
        let start = self.started;
        self.open(
            mode,
            phase,
            if phase == "reading" { start } else { start + 5 },
            start + 90_000,
        )
    }

    fn page(&self) -> Result<Vec<Value>> {
        super::super::jobs(&self.store, &self.task)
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
            "{sql} must deny the selected whole page"
        );
        assert_eq!(self.changes(), writes, "history is read-only");
        self.store
            .conn
            .execute_batch("ROLLBACK TO damaged; RELEASE damaged")
            .unwrap();
        assert_eq!(self.page().unwrap(), before);
    }
}

#[test]
fn r2986_language_history_preserves_exact_modes_and_normal_active_stages() {
    for mode in MODES {
        for state in ["reading", "cancelling", "ready"] {
            let mut f = Fixture::new();
            let id = f.add(mode, state);
            let writes = f.changes();
            let page = f.page().unwrap();
            assert_eq!(page.len(), 1);
            let row = &page[0];
            assert_eq!(row["operationId"], id);
            assert_eq!(row["action"], mode.scope.action());
            assert_eq!(row["recipe"], mode.recipe);
            assert_eq!(row["state"], state);
            assert_eq!(row.get("view").and_then(Value::as_str), mode.view);
            assert_eq!(
                row["exitCode"],
                if state == "ready" {
                    json!(0)
                } else {
                    Value::Null
                }
            );
            assert_eq!(f.changes(), writes);
            if mode.view.is_some() {
                f.store.conn.execute("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                    VALUES(?1,'desktop:main','worker.language.owner-line.v1','confirmed','prepared',?2)",
                    params![format!("{id}.line.separate"),f.started+10]).unwrap();
                assert_eq!(f.page().unwrap(), page);
            }
        }
    }
    // History is factual, not a check that an operation could still grant
    // authority. A genuine ready/reading can be elapsed; cancellation
    // may begin at or after the original deadline.
    for phase in ["reading", "ready", "cancelling"] {
        let mut f = Fixture::new();
        let start = f.started;
        let at = match phase {
            "reading" => start,
            "ready" => start + 5,
            _ => start + 1_001,
        };
        f.open(MODES[3], phase, at, start + 1_000);
        assert_eq!(f.page().unwrap()[0]["state"], phase);
    }
}

#[test]
fn r2987_language_history_denies_missing_duplicate_or_contradictory_master_and_job() {
    for mode in MODES {
        for phase in ["reading", "cancelling", "ready"] {
            let mut f = Fixture::new();
            let id = f.add(mode, phase);
            for sql in [
                "DELETE FROM audit_log WHERE operation_id=?1",
                "UPDATE audit_log SET actor='foreign' WHERE operation_id=?1",
                "UPDATE audit_log SET decision='revoked' WHERE operation_id=?1",
                "UPDATE audit_log SET result='revoked' WHERE operation_id=?1",
                "UPDATE audit_log SET created_at=created_at+1 WHERE operation_id=?1",
                "UPDATE audit_log SET policy='worker.workspace.build.v1' WHERE operation_id=?1",
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
                "DELETE FROM workspace_jobs WHERE operation_id=?1",
            ] {
                f.fault(sql, &id);
            }
            // The production job seal already rejects changing an issued
            // recipe/exit. Test defense in depth against a damaged stored
            // projection without disabling or changing the real trigger.
            let c = &f.store.conn;
            assert!(
                c.execute(
                    "UPDATE workspace_jobs SET recipe='node-tests' WHERE operation_id=?1",
                    [&id]
                )
                .is_err()
            );
            let stale = if phase == "ready" {
                "UPDATE workspace_jobs SET exit_code=NULL WHERE operation_id=?1"
            } else {
                "UPDATE workspace_jobs SET exit_code=0 WHERE operation_id=?1"
            };
            assert!(c.execute(stale, [&id]).is_err());
            c.execute_batch(
                "CREATE TEMP TABLE workspace_jobs AS SELECT * FROM main.workspace_jobs",
            )
            .unwrap();
            f.fault(
                "UPDATE workspace_jobs SET recipe='node-tests' WHERE operation_id=?1",
                &id,
            );
            f.fault(stale, &id);
            if phase == "ready" {
                f.fault(
                    "UPDATE workspace_jobs SET exit_code=1 WHERE operation_id=?1",
                    &id,
                );
            }
            c.execute_batch("DROP TABLE temp.workspace_jobs").unwrap();
            assert_eq!(f.page().unwrap().len(), 1);
        }
    }
}

#[test]
fn r2988_language_history_requires_independent_original_and_current_mode_events() {
    for (mode, other) in [
        (MODES[3], MODES[0]),
        (MODES[6], MODES[4]),
        (MODES[7], MODES[2]),
    ] {
        for phase in ["reading", "ready", "cancelling"] {
            let mut f = Fixture::new();
            let id = f.add(mode, phase);
            // A fully plausible substituted ordinary or other header
            // master cannot erase the independent original worker view.
            let c = &f.store.conn;
            c.execute_batch("SAVEPOINT cross_mode").unwrap();
            c.execute(
                "UPDATE audit_log SET policy=?1 WHERE operation_id=?2",
                params![other.policy, id],
            )
            .unwrap();
            assert!(f.page().is_err());
            c.execute_batch("ROLLBACK TO cross_mode; RELEASE cross_mode")
                .unwrap();
            // Independently replace every event with a different otherwise
            // canonical view, leaving the original human decision intact.
            c.execute_batch("SAVEPOINT cross_event").unwrap();
            let mut event_rows = c.prepare(
                "SELECT seq,projection_json FROM events WHERE event_type='domain.session.operation'
                   AND json_extract(projection_json,'$.operationId')=?1"
            ).unwrap();
            let events = event_rows
                .query_map([&id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            drop(event_rows);
            for (seq, raw) in events {
                let mut body: Value = serde_json::from_str(&raw).unwrap();
                if let Some(view) = other.view {
                    body["view"] = json!(view);
                } else {
                    body.as_object_mut().unwrap().remove("view");
                }
                c.execute(
                    "UPDATE events SET projection_json=?1 WHERE seq=?2",
                    params![body.to_string(), seq],
                )
                .unwrap();
            }
            assert!(f.page().is_err());
            c.execute_batch("ROLLBACK TO cross_event; RELEASE cross_event")
                .unwrap();
            for sql in [
                "DELETE FROM events WHERE event_type='domain.session.operation' AND json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET entity_id='foreign' WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET run_id='foreign' WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET generation='foreign' WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET revision=revision+1 WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET created_at=created_at+1 WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET projection_json=json_remove(projection_json,'$.view') WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET projection_json=json_set(projection_json,'$.action','workspace.build') WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET projection_json=json_set(projection_json,'$.state','revoked') WHERE json_extract(projection_json,'$.operationId')=?1",
                "UPDATE events SET projection_json='{' WHERE json_extract(projection_json,'$.operationId')=?1",
                "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE json_extract(projection_json,'$.operationId')=?1",
            ] {
                f.fault(sql, &id);
            }
            if phase != "reading" {
                f.fault("DELETE FROM events WHERE json_extract(projection_json,'$.operationId')=?1 AND json_extract(projection_json,'$.state')!='reading'",&id);
            }
            c.execute("INSERT INTO events(generation,entity_id,revision,event_type,projection_json,created_at) VALUES('g','unrelated',1,'domain.session.operation','{',?1)",[f.started]).unwrap();
            assert_eq!(f.page().unwrap().len(), 1);
        }
    }
}

#[test]
fn r2989_language_history_keeps_terminal_and_unrelated_workspace_recipes_and_page_semantics() {
    let mut f = Fixture::new();
    let terminal = f.add(MODES[3], "consumed");
    let build = f.add(BUILD, "reading");
    let language = f.add(MODES[1], "reading");
    let c = &f.store.conn;
    // Old terminal history and ordinary build semantics are unchanged.
    for id in [&terminal, &build] {
        c.execute("DELETE FROM audit_log WHERE operation_id=?1", [id])
            .unwrap();
        c.execute(
            "DELETE FROM events WHERE json_extract(projection_json,'$.operationId')=?1",
            [id],
        )
        .unwrap();
    }
    let page = f.page().unwrap();
    assert_eq!(page.len(), 3);
    assert!(
        page.iter()
            .any(|r| r["operationId"] == terminal && r["state"] == "consumed")
    );
    assert!(
        page.iter()
            .any(|r| r["operationId"] == build && r["recipe"] == "python-bytecode")
    );
    f.fault(
        "DELETE FROM workspace_jobs WHERE operation_id=?1",
        &language,
    );
    f.fault("DELETE FROM audit_log WHERE operation_id=?1", &language);
    // Previously missing terminal job is still omitted, not a new failure.
    c.execute(
        "DELETE FROM workspace_jobs WHERE operation_id=?1",
        [&terminal],
    )
    .unwrap();
    assert_eq!(f.page().unwrap().len(), 2);

    let mut f = Fixture::new();
    let older = f.add(MODES[3], "reading");
    let mut newest = String::new();
    for _ in 0..20 {
        newest = f.add(MODES[0], "ready");
    }
    // Selection is the actual bounded newest page; do not turn unrelated
    // evidence outside it into an artificial global denial.
    f.store
        .conn
        .execute("DELETE FROM workspace_jobs WHERE operation_id=?1", [&older])
        .unwrap();
    let page = f.page().unwrap();
    assert_eq!(page.len(), 20);
    assert!(!page.iter().any(|item| item["operationId"] == older));
    f.fault("DELETE FROM workspace_jobs WHERE operation_id=?1", &newest);
}

#[test]
fn r2990_language_history_denies_noncanonical_phase_timing_without_requiring_live_authority() {
    for phase in ["reading", "cancelling", "ready"] {
        let mut f = Fixture::new();
        let id = f.add(MODES[0], phase);
        let c = &f.store.conn;
        // Real receipt guards prohibit editing identity or expiry. A
        // temporary damaged read projection leaves those protections intact.
        assert!(
            c.execute(
                "UPDATE worker_session_receipts SET expires_at=expires_at+1 WHERE operation_id=?1",
                [&id]
            )
            .is_err()
        );
        c.execute_batch("CREATE TEMP TABLE worker_session_receipts AS SELECT rowid AS rowid,* FROM main.worker_session_receipts").unwrap();
        f.fault(
            "UPDATE worker_session_receipts SET expires_at=started_at+90001 WHERE operation_id=?1",
            &id,
        );
        f.fault(
            "UPDATE worker_session_receipts SET updated_at=started_at-1 WHERE operation_id=?1",
            &id,
        );
        if phase == "reading" {
            f.fault(
                "UPDATE worker_session_receipts SET updated_at=started_at+1 WHERE operation_id=?1",
                &id,
            );
        } else if phase == "ready" {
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
