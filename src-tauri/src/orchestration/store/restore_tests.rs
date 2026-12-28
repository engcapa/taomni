//! Profile generation and restore regressions using the real persistent store.
use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams, ErrorCode};

fn queued(store: &mut OrchestrationStore) -> (String, String) {
    let (run, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "p".into(),
                base_ref: "main".into(),
                objective: "Preserved run".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1000,
        )
        .unwrap();
    let (task, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run.clone(),
                title: "Queued task".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec![],
                branch: None,
            },
            1001,
        )
        .unwrap();
    (run, task)
}

#[test]
fn generation_change_freezes_queued_work_and_revokes_automation_not_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orchestration.db");
    let (run, task) = {
        let mut store = OrchestrationStore::open(&path, "g1").unwrap();
        let (run, task) = queued(&mut store);
        store.conn.execute_batch(
            "INSERT INTO automation_triggers(id,kind,owner,project_id,timezone,schedule,config_json,enabled,updated_at_ms,blocked_slot_sec,blocked_reason)
             VALUES('t','cron','human','p','UTC','* * * * *','{}',1,1,60,'budget');
             INSERT INTO webhook_deliveries(delivery_id,trigger_id,received_at_ms,payload_sha256,state) VALUES('d','t',1,'hash','blocked_budget');
             INSERT INTO webhook_deliveries(delivery_id,trigger_id,received_at_ms,payload_sha256,state) VALUES('done','t',1,'hash','fired');
             INSERT INTO pr_delivery(id,generation,actor,binding,phase,expires) VALUES('preview','g1','human','{}','preview',100);
             INSERT INTO pr_delivery(id,generation,actor,binding,phase,expires) VALUES('done','g1','human','{}','applied',100);"
        ).unwrap();
        store.conn.execute("INSERT INTO mobile_handovers(id,run_id,generation,device,target,state,expires,created,direction,device_epoch) VALUES('offer',?1,'g1','phone','project','pending',100,1,'desktop',1)",[&run]).unwrap();
        store.conn.execute("INSERT INTO pr_watches(pr_key,run_id,task_id,host,repo_id,pr_number,head_oid,base_ref,updated_at_ms) VALUES('pr',?1,?2,'github.com','example/project',1,'head','main',1)",params![run,task]).unwrap();
        store.conn.execute("INSERT INTO pr_revision_queue(pr_key,head,wake_seq,plan) VALUES('pr','head',1,'{}')",[]).unwrap();
        store.conn.execute_batch(r#"INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,state,receipt_json,expires_at,created_at) VALUES('g1','p','mcp.grant_create','old','hash','applied','{"tokenOnce":"old-secret"}',100,1);"#).unwrap();
        (run, task)
    };
    {
        let same = OrchestrationStore::open(&path, "g1").unwrap();
        assert_eq!(
            same.conn
                .query_row("SELECT state FROM runs WHERE id=?1", [&run], |r| r
                    .get::<_, String>(0))
                .unwrap(),
            "active"
        );
        assert_eq!(
            same.conn
                .query_row(
                    "SELECT enabled FROM automation_triggers WHERE id='t'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        let receipt: String = same
            .conn
            .query_row(
                "SELECT receipt_json FROM idempotency_keys WHERE request_id='old'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!receipt.contains("old-secret"));
    }
    let mut restored = OrchestrationStore::open(&path, "g2").unwrap();
    assert!(restored.claim_next(2000).unwrap().is_none());
    assert_eq!(
        restored
            .conn
            .query_row("SELECT state FROM runs WHERE id=?1", [&run], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "frozen"
    );
    assert_eq!(
        restored
            .conn
            .query_row("SELECT state FROM tasks WHERE id=?1", [&task], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "ready"
    );
    for (sql, expected) in [
        (
            "SELECT state FROM mobile_handovers WHERE id='offer'",
            "revoked",
        ),
        (
            "SELECT state FROM webhook_deliveries WHERE delivery_id='d'",
            "expired",
        ),
        (
            "SELECT state FROM webhook_deliveries WHERE delivery_id='done'",
            "fired",
        ),
        (
            "SELECT pause_reason FROM pr_watches WHERE pr_key='pr'",
            "backup_restore",
        ),
        ("SELECT phase FROM pr_delivery WHERE id='done'", "applied"),
    ] {
        assert_eq!(
            restored
                .conn
                .query_row(sql, [], |r| r.get::<_, String>(0))
                .unwrap(),
            expected
        );
    }
    for sql in [
        "SELECT enabled FROM automation_triggers WHERE id='t'",
        "SELECT COUNT(*) FROM pr_revision_queue",
        "SELECT COUNT(*) FROM pr_delivery WHERE id='preview'",
    ] {
        assert_eq!(
            restored
                .conn
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    restored
        .conn
        .execute("UPDATE tasks SET state='failed' WHERE id=?1", [&task])
        .unwrap();
    assert_eq!(
        restored.retry_task(&task, 2001).unwrap_err().code,
        ErrorCode::ProfileChanged
    );
    let (new_run, _) = queued(&mut restored);
    assert_eq!(restored.claim_next(2002).unwrap().unwrap().run_id, new_run);
}

#[test]
fn backup_frozen_run_never_claims_even_if_profile_generation_is_reused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.db");
    let dest = dir.path().join("snapshot.db");
    let mut store = OrchestrationStore::open(&path, "g").unwrap();
    let (run, _) = queued(&mut store);
    store.backup_to_path(&dest).unwrap();
    let mut copy = OrchestrationStore::open(&dest, "g").unwrap();
    assert!(copy.claim_next(2000).unwrap().is_none());
    assert_eq!(
        copy.conn
            .query_row("SELECT state FROM runs WHERE id=?1", [&run], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "frozen"
    );
    assert_eq!(store.claim_next(2000).unwrap().unwrap().run_id, run);
}

/// Deterministic 1/3/5-slot scheduler envelope. This measures the in-process
/// store only; process startup, provider latency and OS reclamation require CI.
#[test]
fn slot_capacity_one_three_five_never_reuses_unconfirmed_worker_slot() {
    use crate::orchestration::contract::{WorkerDoneParams, WorkerOutcome};
    for slots in [1, 3, 5] {
        let start = std::time::Instant::now();
        let mut store = OrchestrationStore::open_in_memory("slot-test").unwrap();
        assert_eq!(store.set_max_concurrent_slots(slots), slots);
        for _ in 0..(slots * 2 + 1) {
            queued(&mut store);
        }
        let active = (0..slots)
            .map(|i| {
                let claim = store.claim_next(3000 + i as i64).unwrap().unwrap();
                store
                    .mark_dispatch_active(&claim.dispatch_id, 3010 + i as i64)
                    .unwrap();
                claim
            })
            .collect::<Vec<_>>();
        assert!(store.claim_next(3100).unwrap().is_none());
        for claim in &active {
            store
                .worker_done(
                    &WorkerDoneParams {
                        task_id: claim.task_id.clone(),
                        dispatch_id: claim.dispatch_id.clone(),
                        revision: "2".into(),
                        outcome: WorkerOutcome::Succeeded,
                        evidence_refs: vec![],
                    },
                    3101,
                )
                .unwrap();
        }
        assert!(
            store.claim_next(3102).unwrap().is_none(),
            "unconfirmed exits cannot free capacity"
        );
        for claim in &active {
            store.confirm_stop(&claim.dispatch_id, 3103).unwrap();
        }
        for _ in 0..slots {
            assert!(store.claim_next(3104).unwrap().is_some());
        }
        assert!(store.claim_next(3105).unwrap().is_none());
        eprintln!("store scheduler {slots} slots: {:?}", start.elapsed());
    }
}

#[test]
#[cfg(windows)]
#[ignore = "hosted Windows only: actual SQLite WAL and writer handle lifetime"]
fn native_private_profile_wal_reopen_and_refuse_linked_database() {
    use crate::orchestration::service::OrchestrationService;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profile");
    taomni_profile_locks::windows_private_files::create_sqlite_directory(&root).unwrap();
    let db = root.join("orchestration.db");
    let service = OrchestrationService::open_persistent(&root, "profile-a").unwrap();
    let (run, _) = service.with_store(|store| Ok(queued(store))).unwrap();
    assert!(root.join("orchestration.db-wal").is_file());
    assert!(root.join("orchestration.db-shm").is_file());
    assert!(std::fs::rename(&db, root.join("moved.db")).is_err());
    assert!(OrchestrationService::open_persistent(&root, "profile-a").is_err());
    let observer = OrchestrationService::open_read_only(&root, "profile-a").unwrap();
    observer
        .with_store(|store| {
            let id: String = store
                .conn
                .query_row("SELECT id FROM runs", [], |r| r.get(0))
                .unwrap();
            assert_eq!(id, run);
            Ok(())
        })
        .unwrap();
    drop(observer);
    drop(service);
    drop(OrchestrationService::open_persistent(&root, "profile-a").unwrap());
    let before = std::fs::read(&db).unwrap();
    let alias = root.join("linked.db");
    std::fs::hard_link(&db, &alias).unwrap();
    assert!(OrchestrationService::open_persistent(&root, "profile-b").is_err());
    assert!(OrchestrationService::open_read_only(&root, "profile-b").is_err());
    assert_eq!(std::fs::read(&alias).unwrap(), before);
}
