use super::*;
#[path = "group_tests.rs"]
mod groups;
#[path = "owner_release_tests.rs"]
mod owner_release;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};

fn run(s: &mut OrchestrationStore, owner: &str, objective: &str) -> String {
    s.create_run(
        owner,
        &CreateRunParams {
            project_id: "project".into(),
            base_ref: "main".into(),
            objective: objective.into(),
            lead_agent: "Codex".into(),
            policy_ref: None,
        },
        100,
    )
    .unwrap()
    .0
}

fn task(s: &mut OrchestrationStore, id: &str, title: &str) -> String {
    s.create_task(
        &CreateTaskParams {
            run_id: id.into(),
            title: title.into(),
            agent_id: "Codex".into(),
            parent_task_id: None,
            depends_on: vec![],
            requested_scope: vec!["worktree:read".into()],
            spec: json!({"private":"specmarker"}),
            branch: None,
        },
        101,
    )
    .unwrap()
    .0
}

fn request(id: &str, cmd: Value) -> Request {
    serde_json::from_value(json!({"generation":"g","runId":id,"command":cmd})).unwrap()
}

fn apply(s: &mut OrchestrationStore, id: &str, cmd: Value) -> Result<Value> {
    let req = request(id, cmd);
    s.atomic(|s| req.apply(s, 1))
}

fn binding(item: &Value) -> Value {
    json!({"indexRef":item["indexRef"],"revision":item["revision"],"source":item["source"]})
}
fn begin(s: &mut OrchestrationStore, id: &str, source: &str) -> Value {
    let status = apply(
        s,
        id,
        json!({"type":"start","source":source,"confirmed":true}),
    )
    .unwrap();
    status["indexes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["source"] == source)
        .unwrap()
        .clone()
}
fn search(s: &mut OrchestrationStore, id: &str, indexes: &[Value], q: &str) -> Result<Value> {
    apply(s, id, json!({"type":"query","indexes":indexes,"query":q})).map(|v| v["results"].clone())
}

#[test]
fn r202_index_is_owner_bound_source_specific_and_returns_only_verified_references() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let own = run(&mut s, "desktop-human", "仓库授权检索 Audit");
    let other = run(&mut s, "desktop-human", "othermarker");
    let foreign = run(&mut s, "different", "private");
    let first = task(&mut s, &own, "Audit approved queue");
    task(&mut s, &own, "Audit password=secretmarker");
    task(&mut s, &other, "Audit unrelated");
    let claim = s.claim_next(102).unwrap().unwrap();
    let selected_task: String = s
        .conn
        .query_row(
            "SELECT task_id FROM dispatches WHERE id=?1",
            [&claim.dispatch_id],
            |r| r.get(0),
        )
        .unwrap();
    s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
           VALUES('local-session',?1,'Codex','release','profilemarker','privatemarker','privateworkspace',102)",[&claim.dispatch_id]).unwrap();
    let seq = s
        .append_event(
            Some(&own),
            &first,
            1,
            "audit.queued",
            &json!({"data":"payloadmarker"}),
            103,
        )
        .unwrap();

    for cmd in [
        json!({"type":"status"}),
        json!({"type":"start","source":"tasks","confirmed":true}),
    ] {
        assert!(apply(&mut s, &foreign, cmd).is_err());
    }
    assert!(
        apply(
            &mut s,
            &own,
            json!({"type":"start","source":"tasks","confirmed":false})
        )
        .is_err()
    );
    let primary = binding(&begin(&mut s, &own, "objective"));
    let tasks = begin(&mut s, &own, "tasks");
    assert_eq!(tasks["indexed"], 1);
    assert_eq!(tasks["excluded"], 1);
    let tasks = binding(&tasks);
    let events = binding(&begin(&mut s, &own, "events"));
    let session_scope = claim.run_id.clone();
    let sessions = binding(&begin(&mut s, &session_scope, "sessions"));
    let selected = vec![primary.clone(), tasks.clone(), events.clone()];
    let hits = search(&mut s, &own, &selected, "AUDIT").unwrap();
    assert_eq!(hits[0]["entities"], json!([own]));
    assert_eq!(hits[1]["entities"], json!([first]));
    assert_eq!(hits[2]["entities"], json!([seq.to_string()]));
    assert!(!hits.to_string().contains("approved"));
    assert!(!hits.to_string().contains("payloadmarker"));
    assert_eq!(
        search(&mut s, &own, &selected, "授权").unwrap()[0]["entities"],
        json!([own])
    );
    assert_eq!(
        search(&mut s, &own, &selected, "权授").unwrap()[0]["entities"],
        json!([])
    );
    for q in [
        "secretmarker",
        "specmarker",
        "payloadmarker",
        "othermarker",
        "Audit OR othermarker",
    ] {
        assert!(
            search(&mut s, &own, &selected, q)
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .all(|x| x["entities"] == json!([]))
        );
    }
    for q in ["privatemarker", "profilemarker", "privateworkspace"] {
        assert_eq!(
            search(&mut s, &session_scope, std::slice::from_ref(&sessions), q).unwrap()[0]["entities"],
            json!([])
        );
    }
    assert_eq!(
        search(
            &mut s,
            &session_scope,
            std::slice::from_ref(&sessions),
            "codex"
        )
        .unwrap()[0]["entities"],
        json!(["local-session"])
    );
    assert!(search(&mut s, &own, &[tasks.clone(), tasks.clone()], "audit").is_err());
    assert!(search(&mut s, &other, std::slice::from_ref(&tasks), "audit").is_err());
    assert!(search(&mut s, &own, &selected, "hello\n").is_err());
    let postings: String = s
        .conn
        .query_row(
            "SELECT group_concat(terms) FROM history_postings",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        !postings.contains("audit") && !postings.contains("授权") && !postings.contains("marker")
    );
    s.conn
        .execute("UPDATE tasks SET title='new text' WHERE id=?1", [&first])
        .unwrap();
    assert!(search(&mut s, &own, &selected, "audit").is_err());
    assert!(search(&mut s, &own, &[primary], "audit").is_ok());
    assert!(
        apply(
            &mut s,
            &own,
            json!({"type":"forget","current":tasks,"confirmed":true})
        )
        .is_err()
    );
    s.conn.execute("UPDATE sessions SET version='other' WHERE dispatch_id IN (SELECT id FROM dispatches WHERE task_id=?1)",[selected_task]).unwrap();
    assert!(search(&mut s, &session_scope, &[sessions], "codex").is_err());
}

#[test]
fn r202_partial_pages_resume_across_reopen_reject_duplicate_cursors_and_scrub_backups() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.db");
    let archive = dir.path().join("snapshot.db");
    let mut s = OrchestrationStore::open(&path, "g").unwrap();
    let id = run(&mut s, "desktop-human", "durable");
    for i in 0..67 {
        s.append_event(
            Some(&id),
            &id,
            1,
            "repeated.item",
            &json!({"body":i}),
            101 + i,
        )
        .unwrap();
    }
    let partial = begin(&mut s, &id, "events");
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["indexed"], 32);
    let cursor = binding(&partial);
    assert!(search(&mut s, &id, std::slice::from_ref(&cursor), "item").is_err());
    drop(s);
    let mut s = OrchestrationStore::open(&path, "g").unwrap();
    let next = json!({"type":"continue","current":cursor});
    let response = apply(&mut s, &id, next.clone()).unwrap();
    assert_eq!(response["indexes"][0]["indexed"], 64);
    assert!(apply(&mut s, &id, next).is_err());
    let complete = apply(
        &mut s,
        &id,
        json!({"type":"continue","current":binding(&response["indexes"][0])}),
    )
    .unwrap();
    assert_eq!(complete["indexes"][0]["state"], "ready");
    let handle = binding(&complete["indexes"][0]);
    let matches = search(&mut s, &id, std::slice::from_ref(&handle), "item").unwrap();
    assert_eq!(matches[0]["entities"].as_array().unwrap().len(), 20);
    assert_eq!(matches[0]["more"], true);
    s.backup_to_path(&archive).unwrap();
    let db = rusqlite::Connection::open(&archive).unwrap();
    for table in ["history_documents", "history_postings", "history_indexes"] {
        assert_eq!(
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    assert!(
        apply(
            &mut s,
            &id,
            json!({"type":"forget","current":handle,"confirmed":false})
        )
        .is_err()
    );
    let gone = apply(
        &mut s,
        &id,
        json!({"type":"forget","current":handle,"confirmed":true}),
    )
    .unwrap();
    assert_eq!(gone["indexes"], json!([]));
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM history_postings", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(search(&mut s, &id, &[handle], "item").is_err());
}

#[test]
fn r202_new_generation_and_concurrent_source_changes_revoke_earlier_reviews() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.db");
    let mut s = OrchestrationStore::open(&path, "g").unwrap();
    let id = run(&mut s, "desktop-human", "private");
    let tasks = begin(&mut s, &id, "tasks");
    task(&mut s, &id, "changed");
    assert!(
        apply(
            &mut s,
            &id,
            json!({"type":"start","source":"tasks","previous":binding(&tasks),"confirmed":true})
        )
        .is_err()
    );
    let status = apply(&mut s, &id, json!({"type":"status"})).unwrap();
    assert_eq!(status["indexes"][0]["state"], "stale");
    let old = binding(&status["indexes"][0]);
    let replace = json!({"type":"start","source":"tasks","previous":old,"confirmed":true});
    s.conn
        .execute_batch(
            "CREATE TRIGGER fail_index BEFORE INSERT ON history_documents
        BEGIN SELECT RAISE(ABORT,'index insert failed'); END;",
        )
        .unwrap();
    assert!(apply(&mut s, &id, replace.clone()).is_err());
    assert_eq!(
        apply(&mut s, &id, json!({"type":"status"})).unwrap(),
        status
    );
    s.conn.execute_batch("DROP TRIGGER fail_index").unwrap();
    let rebuilt = apply(&mut s, &id, replace).unwrap();
    assert_ne!(rebuilt["indexes"][0]["indexRef"], tasks["indexRef"]);
    drop(s);
    let s = OrchestrationStore::open(&path, "new").unwrap();
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM history_indexes", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn r202_search_ipc_requires_main_primary_and_an_unlocked_current_profile() {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(OrchestrationService::open_persistent(dir.path(), "g").unwrap());
    let id = host
        .commit(|s| Ok(run(s, "desktop-human", "bound")))
        .unwrap();
    let start = || {
        request(
            &id,
            json!({"type":"start","source":"objective","confirmed":true}),
        )
    };
    assert!(execute(host.clone(), "detached", start()).await.is_err());
    let mut foreign = start();
    foreign.generation = "elsewhere".into();
    assert!(execute(host.clone(), "main", foreign).await.is_err());
    host.on_vault_locked(now_ms()).unwrap();
    assert!(execute(host.clone(), "main", start()).await.is_err());
    host.on_vault_unlocked();
    let view = execute(host.clone(), "main", start()).await.unwrap();
    assert_eq!(view["indexes"][0]["indexed"], 1);
    let observer = Arc::new(OrchestrationService::open_read_only(dir.path(), "g").unwrap());
    assert!(
        execute(observer, "main", request(&id, json!({"type":"status"})))
            .await
            .is_err()
    );
    assert!(serde_json::from_value::<Request>(json!({"runId":id,"generation":"g","command":{"type":"start","source":"personal","confirmed":true}})).is_err());
    assert!(
        serde_json::from_value::<Request>(
            json!({"runId":id,"generation":"g","command":{"type":"status","role":"human"}})
        )
        .is_err()
    );
}

#[test]
fn r202_v27_migration_never_enrolls_existing_history_and_replacement_revokes_handles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut old = OrchestrationStore::open(&path, "g").unwrap();
    let id = run(&mut old, "desktop-human", "news");
    let other = run(&mut old, "desktop-human", "different");
    let seq = old
        .append_event(Some(&id), &id, 1, "news", &json!({}), 100)
        .unwrap();
    let drops: Vec<String> = old.conn.prepare(
        "SELECT 'DROP TRIGGER '||name FROM sqlite_master WHERE type='trigger' AND name GLOB 'history_*'"
    ).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    for drop_trigger in drops {
        old.conn.execute_batch(&drop_trigger).unwrap();
    }
    old.conn.execute_batch(
        "DROP TABLE history_postings; DROP TABLE history_documents; DROP TABLE history_indexes;
         DROP INDEX history_run_tasks; DROP INDEX history_run_events; DROP INDEX history_dispatch_sessions;
         PRAGMA user_version=27;"
    ).unwrap();
    drop(old);
    let mut s = OrchestrationStore::open(&path, "g").unwrap();
    assert_eq!(
        apply(&mut s, &id, json!({"type":"status"})).unwrap()["indexes"],
        json!([])
    );
    let events = binding(&begin(&mut s, &id, "events"));
    assert_eq!(
        search(&mut s, &id, std::slice::from_ref(&events), "news").unwrap()[0]["entities"],
        json!([seq.to_string()])
    );
    s.conn.execute("INSERT OR REPLACE INTO events(seq,generation,run_id,entity_id,revision,event_type,projection_json,created_at)
        VALUES(?1,'g',?2,?2,2,'different','{}',101)",params![i64::try_from(seq).unwrap(),other]).unwrap();
    assert!(search(&mut s, &id, &[events], "news").is_err());
}

#[test]
fn r202_archive_forgets_only_its_own_indexes_and_rolls_back_on_failure() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let id = run(&mut s, "desktop-human", "important");
    let other = run(&mut s, "desktop-human", "separate");
    let handle = binding(&begin(&mut s, &id, "objective"));
    begin(&mut s, &id, "events");
    let other_handle = binding(&begin(&mut s, &other, "objective"));
    s.conn.execute_batch(
        "CREATE TRIGGER archive_failure BEFORE DELETE ON history_indexes WHEN OLD.source='events'
         BEGIN SELECT RAISE(ABORT,'unavailable'); END;"
    ).unwrap();
    assert!(s.atomic(|s| s.archive_run(&id, 204)).is_err());
    assert_eq!(
        search(&mut s, &id, std::slice::from_ref(&handle), "important").unwrap()[0]["entities"],
        json!([id])
    );
    s.conn
        .execute_batch("DROP TRIGGER archive_failure")
        .unwrap();
    s.atomic(|s| s.archive_run(&id, 205)).unwrap();
    for table in ["history_indexes", "history_documents", "history_postings"] {
        assert_eq!(
            s.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    assert!(search(&mut s, &id, &[handle], "important").is_err());
    assert!(
        apply(
            &mut s,
            &id,
            json!({"type":"start","source":"objective","confirmed":true})
        )
        .is_err()
    );
    assert_eq!(
        search(
            &mut s,
            &other,
            std::slice::from_ref(&other_handle),
            "separate"
        )
        .unwrap()[0]["entities"],
        json!([other])
    );
    s.conn
        .execute("UPDATE runs SET state='frozen' WHERE id=?1", [&other])
        .unwrap();
    assert!(search(&mut s, &other, &[other_handle], "separate").is_err());
}

#[test]
fn r202_index_quota_cannot_evict_another_run_and_rebuild_reuses_only_the_owned_slot() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let id = run(&mut s, "desktop-human", "all");
    let current = binding(&begin(&mut s, &id, "objective"));
    for i in 1..32 {
        let run_id = run(&mut s, "desktop-human", &format!("other {i}"));
        begin(&mut s, &run_id, "objective");
    }
    let error = apply(
        &mut s,
        &id,
        json!({"type":"start","source":"tasks","confirmed":true}),
    )
    .unwrap_err();
    assert_eq!(error.message_key, "orch.error.historyIndexCapacity");
    let rebuilt = apply(
        &mut s,
        &id,
        json!({"type":"start","source":"objective","previous":current,"confirmed":true}),
    )
    .unwrap();
    assert_ne!(rebuilt["indexes"][0]["indexRef"], current["indexRef"]);
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM history_indexes", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        32
    );
}

#[path = "archive_orphan_tests.rs"]
mod archive_orphan;

#[path = "terminal_wait_tests.rs"]
mod terminal_waits;
