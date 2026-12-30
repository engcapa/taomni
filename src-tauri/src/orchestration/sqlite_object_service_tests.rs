use super::*;
use crate::orchestration::contract::{
    CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse,
};
use std::{fs, os::unix::fs::symlink};

#[path = "sqlite_object_service/owner_tests.rs"]
mod owner_tests;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    service: Arc<OrchestrationService>,
    lease: crate::orchestration::ipc::ProxyLease,
    human: AuthenticatedPrincipal,
    worker: AuthenticatedPrincipal,
    dispatch: String,
}

impl Fixture {
    fn new() -> Self {
        Self::with_persistence(false)
    }

    fn with_persistence(persistent: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("worktree");
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        fs::OpenOptions::new()
            .mode(0o600)
            .create_new(true)
            .write(true)
            .open(root.join("data.db"))
            .unwrap();
        let conn = rusqlite::Connection::open(root.join("data.db")).unwrap();
        conn.execute_batch("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT DEFAULT 'private_default'); INSERT INTO items VALUES(1,'private_row'); CREATE TABLE unselected(private_column BLOB); CREATE VIEW view_items AS SELECT * FROM items;").unwrap();
        drop(conn);
        let service = if persistent {
            OrchestrationService::open_persistent(dir.path(), "sqlite-object").unwrap()
        } else {
            OrchestrationService::open_in_memory("sqlite-object").unwrap()
        };
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let (run,dispatch,epoch,task) = service.commit(|s| {
            let (run,_) = s.create_run("desktop-human", &CreateRunParams {
                project_id:root.to_string_lossy().into_owned(),base_ref:"main".into(),objective:"Read table metadata".into(),lead_agent:"Claude Code".into(),policy_ref:None
            },now_ms())?;
            let (task,_,_) = s.create_task(&CreateTaskParams {
                run_id:run.clone(),title:"Read metadata".into(),agent_id:"Claude Code".into(),parent_task_id:None,
                depends_on:vec![],spec:json!({}),requested_scope:vec!["worktree:read".into(), ACTION.into()],branch:None
            },now_ms())?;
            let claim = s.claim_next(now_ms())?.unwrap();
            assert_eq!(claim.task_id,task);
            s.mark_dispatch_active(&claim.dispatch_id,now_ms())?;
            s.conn.execute(
                "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
                 VALUES('sqlite-wt',?1,?2,?3,?3,'taomni/read','0123456789abcdef0123456789abcdef01234567',?4,?5)",
                params![run,task,root.to_str().unwrap(),claim.dispatch_id,now_ms()]
            ).map_err(|e|store_err("setup SQLite object fixture",e))?;
            Ok((run,claim.dispatch_id,claim.epoch,task))
        }).unwrap();
        let subject = format!("worker:{task}");
        let lease = service
            .leases
            .issue(
                subject.clone(),
                PrincipalRole::Worker,
                service.generation(),
                service.instance_id(),
                Some(run.clone()),
                Some(dispatch.clone()),
                epoch as u64,
                "cli",
                now_ms(),
            )
            .unwrap();
        let worker = AuthenticatedPrincipal {
            subject,
            role: PrincipalRole::Worker,
            channel: "local-ipc".into(),
            device_id: None,
            run_id: Some(run),
            dispatch_id: Some(dispatch.clone()),
            epoch: Some(epoch as u64),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        Self {
            _dir: dir,
            root,
            service: Arc::new(service),
            lease,
            human,
            worker,
            dispatch,
        }
    }
    fn call(
        &self,
        actor: &AuthenticatedPrincipal,
        id: &str,
        command: &str,
        args: Value,
    ) -> OrchestrationResponse {
        self.service.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: command.into(),
                params: args,
            },
        )
    }
    fn read(
        &self,
        id: &str,
        file: &str,
        table: &str,
        ticket: Option<&str>,
    ) -> OrchestrationResponse {
        let mut args = json!({"action":ACTION,"engine":"sqlite","dbPath":file,"tableName":table});
        if let Some(ticket) = ticket {
            args["approvalId"] = json!(ticket);
        }
        self.call(&self.worker, id, "domain.execute", args)
    }
    fn prepare(&self, id: &str) -> (String, Value) {
        let resp = self.read(id, "data.db", "items", None);
        assert!(resp.ok, "{resp:?}");
        let result = resp.result.unwrap();
        assert_eq!(result["state"], "approval_required");
        assert!(result.get("columns").is_none());
        let ticket = result["approvalId"].as_str().unwrap().to_owned();
        let hash = result["previewHash"].clone();
        let preview: String = self
            .service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT preview_json FROM approvals WHERE id=?1",
                        [&ticket],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert!(preview.contains("primaryKeyOrder") && preview.contains("name"));
        for forbidden in [
            "private_default",
            "private_row",
            "unselected",
            "private_column",
        ] {
            assert!(!preview.contains(forbidden));
        }
        let decision = json!({"approvalId":ticket,"expectedRevision":1,"expectedOwnerLabel":"main","previewHash":hash,"decision":"allow"});
        (ticket, decision)
    }
    fn approve(&self, id: &str, decision: &Value) {
        let resp = self.call(&self.human, id, "approval.decide", decision.clone());
        assert!(resp.ok, "{resp:?}");
    }
}

#[test]
fn sqlite_object_requires_exact_person_ticket_and_returns_real_projected_schema() {
    let f = Fixture::new();
    let (ticket, decision) = f.prepare("prepare");
    assert!(
        !f.call(
            &f.worker,
            "worker-allow",
            "approval.decide",
            decision.clone()
        )
        .ok
    );
    let mut mobile = f.human.clone();
    mobile.channel = "mobile:test".into();
    mobile.device_id = Some("qa".into());
    assert!(
        !f.call(&mobile, "mobile-allow", "approval.decide", decision.clone())
            .ok
    );
    f.approve("allow", &decision);
    assert!(
        !f.read("wrong-table", "data.db", "unselected", Some(&ticket))
            .ok
    );
    assert!(
        !f.read("wrong-path", "another.db", "items", Some(&ticket))
            .ok
    );
    let resp = f.read("read", "data.db", "items", Some(&ticket));
    assert!(resp.ok, "{resp:?}");
    let value = resp.result.unwrap();
    assert_eq!(
        value["columns"],
        json!([
            {"name":"id","affinity":"INTEGER","notNull":false,"primaryKeyOrder":1},
            {"name":"name","affinity":"TEXT","notNull":false,"primaryKeyOrder":0}
        ])
    );
    assert_eq!(value["state"], "completed");
    // A lost response cannot be replayed even with a new request ID.
    for id in ["read", "read-again"] {
        let replay = f.read(id, "data.db", "items", Some(&ticket));
        assert!(!replay.ok);
        assert!(replay.result.is_none());
        let err = replay.error.unwrap();
        assert_eq!(err.code, ErrorCode::Conflict);
        assert_eq!(err.message_key, "orch.error.sqliteFreshRequestRequired");
    }
    let (replacement, replacement_decision) = f.prepare("replacement-prepare");
    f.approve("replacement-allow", &replacement_decision);
    assert!(
        f.read("replacement-read", "data.db", "items", Some(&replacement))
            .ok
    );
    let receipt: String = f
        .service
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT receipt_json FROM idempotency_keys WHERE request_id='read'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(receipt, r#"{"domainReceiptRedacted":true}"#);
}

#[test]
fn sqlite_object_reconnect_requires_unchanged_image_and_live_attempt() {
    let f = Fixture::new();
    let (ticket, decision) = f.prepare("prepare");
    f.approve("allow", &decision);
    let conn = rusqlite::Connection::open(f.root.join("data.db")).unwrap();
    conn.execute_batch("ALTER TABLE items ADD COLUMN other REAL;")
        .unwrap();
    drop(conn);
    assert!(!f.read("changed", "data.db", "items", Some(&ticket)).ok);
    let (next, decision) = f.prepare("new-prepare");
    f.approve("new-allow", &decision);
    let resp = f.read("new-read", "data.db", "items", Some(&next));
    assert!(resp.ok, "{resp:?}");
    assert_eq!(resp.result.unwrap()["columnCount"], 3);
    let (last, decision) = f.prepare("last-prepare");
    f.approve("last-allow", &decision);
    f.service
        .with_store(|s| {
            s.conn
                .execute(
                    "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                    params![now_ms(), f.dispatch],
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(!f.read("revoked", "data.db", "items", Some(&last)).ok);
}

#[test]
fn sqlite_object_rejects_nonstatic_or_nonordinary_objects_and_cancelled_work() {
    let f = Fixture::new();
    for table in ["view_items", "Items", "sqlite_master"] {
        assert!(!f.read(table, "data.db", table, None).ok);
    }
    symlink("data.db", f.root.join("alias.db")).unwrap();
    assert!(!f.read("link", "alias.db", "items", None).ok);
    fs::hard_link(f.root.join("data.db"), f.root.join("hard.db")).unwrap();
    assert!(!f.read("hard", "data.db", "items", None).ok);
    fs::remove_file(f.root.join("hard.db")).unwrap();
    fs::write(f.root.join("data.db-wal"), "pending").unwrap();
    assert!(!f.read("sidecar", "data.db", "items", None).ok);
    fs::remove_file(f.root.join("data.db-wal")).unwrap();
    assert!(
        !f.call(
            &f.worker,
            "sql",
            "domain.execute",
            json!({"action":ACTION,"engine":"sqlite",
        "dbPath":"data.db","tableName":"items","sql":"SELECT * FROM items"})
        )
        .ok
    );
    assert!(
        project(
            &f.root,
            "data.db",
            "items",
            Arc::new(AtomicBool::new(true)),
            Instant::now() + Duration::from_secs(1)
        )
        .is_err()
    );
    let (ticket, decision) = f.prepare("prepare");
    f.approve("allow", &decision);
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(!f.read("locked", "data.db", "items", Some(&ticket)).ok);
}

#[test]
fn sqlite_object_approval_is_private_to_main_and_preserves_other_events() {
    let f = Fixture::with_persistence(true);
    let (ticket, decision) = f.prepare("private-prepare");
    let ordinary = f.service.commit(|s| {
        let bound = super::super::authority::resolve_bound_caller(s, &f.worker)?;
        let (id, _, _) = s.create_approval(&OperationPlan {
            run_id: bound.run_id, task_id: bound.task_id, dispatch_id: bound.dispatch_id,
            target_id: "ordinary-target".into(), command: "provider.normal".into(),
            canonical_args: json!({}), person_only: true, owner_label: "main".into(),
            preview: json!({"summary":"ordinary-preview","target":"ordinary-target","branch":"main"}),
            expires_at_ms: Some(now_ms() + 60_000),
        }, now_ms())?;
        Ok(id)
    }).unwrap();
    let main_snapshot = f.service.subscribe("main").unwrap();
    let visible = main_snapshot.approvals.as_array().unwrap();
    assert!(visible.iter().any(|a| {
        a["id"] == ticket
            && a["preview"]["summary"]
                .as_str()
                .unwrap()
                .contains("primaryKeyOrder")
    }));
    assert!(visible.iter().any(|a| a["id"] == ordinary));
    for label in ["mobile:paired", "detached-1"] {
        let snapshot = f.service.subscribe(label).unwrap();
        let entries = snapshot.approvals.as_array().unwrap();
        assert!(!entries.iter().any(|a| a["id"] == ticket));
        assert!(
            entries
                .iter()
                .any(|a| a["id"] == ordinary && a["preview"]["summary"] == "ordinary-preview")
        );
        assert_eq!(snapshot.watermark_seq, main_snapshot.watermark_seq);
    }
    let observer =
        OrchestrationService::open_read_only(f.root.parent().unwrap(), "sqlite-object").unwrap();
    let observation = observer.subscribe("main").unwrap();
    assert!(
        !observation
            .approvals
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == ticket)
    );
    assert!(
        observation
            .approvals
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == ordinary)
    );
    let detached = AuthenticatedPrincipal::desktop_human("detached-1", now_ms());
    let mut mobile = f.human.clone();
    mobile.subject = "mobile:paired".into();
    mobile.channel = "mobile:paired".into();
    mobile.device_id = Some("paired".into());
    mobile.audience = "mobile".into();
    let denied = f.call(
        &mobile,
        "private-mobile",
        "approval.decide",
        decision.clone(),
    );
    assert_eq!(denied.error.unwrap().code, ErrorCode::NotFound);
    let denied = f.call(
        &detached,
        "private-detached",
        "approval.decide",
        decision.clone(),
    );
    assert_eq!(denied.error.unwrap().code, ErrorCode::NotFound);
    assert!(
        !f.call(
            &detached,
            "private-transfer",
            "approval.transfer",
            json!({"approvalId":ticket,"newOwnerLabel":"main"})
        )
        .ok
    );
    f.approve("private-main", &decision);
    assert!(f.read("private-read", "data.db", "items", Some(&ticket)).ok);

    let history = |actor: &AuthenticatedPrincipal, id: &str| {
        let r = f.call(
            actor,
            id,
            "events.since",
            json!({"generation":"sqlite-object","afterSeq":"0"}),
        );
        assert!(r.ok, "{r:?}");
        r.result.unwrap()["events"].as_array().unwrap().clone()
    };
    let main = history(&f.human, "main-events");
    let observer_history = observer.execute(
        &f.human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "observer-events".into(),
            command: "events.since".into(),
            params: json!({"generation":"sqlite-object","afterSeq":"0"}),
        },
    );
    assert!(observer_history.ok);
    let observed = observer_history.result.unwrap()["events"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        !observed.iter().any(|event| event["entityId"] == ticket
            || event["eventType"] == "domain.sqlite_metadata_read")
    );
    assert!(observed.iter().any(|event| event["entityId"] == ordinary));
    assert_eq!(
        observed
            .iter()
            .map(|e| e["seq"].clone())
            .collect::<Vec<_>>(),
        main.iter().map(|e| e["seq"].clone()).collect::<Vec<_>>()
    );
    let private_seqs: Vec<_> = main
        .iter()
        .filter(|event| {
            event["entityId"] == ticket || event["eventType"] == "domain.sqlite_metadata_read"
        })
        .map(|event| event["seq"].clone())
        .collect();
    assert_eq!(private_seqs.len(), 3);
    for actor in [&mobile, &detached] {
        let other = history(actor, "non-main-events");
        assert_eq!(
            main.iter().map(|e| e["seq"].clone()).collect::<Vec<_>>(),
            other.iter().map(|e| e["seq"].clone()).collect::<Vec<_>>()
        );
        assert!(
            other
                .iter()
                .any(|event| event["entityId"] == ordinary
                    && event["eventType"] == "approval.opened")
        );
        for event in other
            .iter()
            .filter(|event| private_seqs.contains(&event["seq"]))
        {
            assert_eq!(event["eventType"], "projection.invalidated");
            assert!(event["projection"].is_null());
            assert!(event["runId"].is_null());
            assert_eq!(event["entityId"], "");
        }
    }
    f.service.on_vault_locked(now_ms()).unwrap();
    let locked = f.service.subscribe("main").unwrap();
    assert!(
        !locked
            .approvals
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == ticket)
    );
    assert!(
        locked
            .approvals
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == ordinary)
    );
}
