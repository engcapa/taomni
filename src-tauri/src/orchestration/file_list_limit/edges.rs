use super::*;

#[tokio::test]
async fn r986_only_original_main_owner_revision_and_live_subscription_can_commit() {
    let f = Data::new();
    let approval = f.prepare(f.scope("manual")).await;
    let input = f.envelope(approval.clone());
    let detached = f.service.subscribe("detached").unwrap();
    assert!(
        !detached
            .capabilities
            .iter()
            .any(|cap| cap == "fs.limitListing")
    );
    assert!(
        control::execute(
            f.service.clone(),
            "detached",
            serde_json::from_value(input.clone()).unwrap()
        )
        .await
        .is_err()
    );
    for (name, value) in [
        ("generation", json!("bad")),
        ("subscriptionId", json!(detached.subscription_id)),
        ("taskId", json!("task-foreign")),
        ("dispatchId", json!("dispatch-foreign")),
        ("runId", json!("run-other")),
        ("revision", json!("bad")),
    ] {
        let mut altered = input.clone();
        altered[name] = value;
        assert!(
            control::execute(
                f.service.clone(),
                "main",
                serde_json::from_value(altered).unwrap()
            )
            .await
            .is_err(),
            "{name}"
        );
    }
    let observer = Arc::new(OrchestrationService::open_read_only(f.profile.path(), "g").unwrap());
    let view = observer.subscribe("main").unwrap();
    assert!(!view.capabilities.iter().any(|c| c == "fs.limitListing"));
    let mut replaced = input.clone();
    replaced["subscriptionId"] = json!(view.subscription_id);
    assert!(
        control::execute(observer, "main", serde_json::from_value(replaced).unwrap())
            .await
            .is_err()
    );
    assert!(
        f.service
            .unsubscribe(f.base["subscriptionId"].as_str().unwrap())
    );
    assert!(f.call(approval).await.is_err());
    assert!(f.list(false, ".").ok);
}

#[tokio::test]
async fn r986_rejects_mixed_job_commands_partial_rows_duplicate_names_and_wrong_action() {
    let f = Data::new();
    let original = f.scope("manual");
    let old = f.status().await;
    let request = |choice: Value| json!({"type":"review","receipt":old["receipt"],"choice":choice});
    let mut worker = f.envelope(request(original.clone()));
    worker["command"] = json!({"type":"history"});
    assert!(serde_json::from_value::<control::Request>(worker.clone()).is_err());
    assert!(
        serde_json::from_value::<crate::orchestration::worker_sessions::Request>(worker).is_err()
    );
    for key in ["secret", "command", "role", "offset", "proof"] {
        let mut data = f.envelope(request(original.clone()));
        data["directoryScope"]["choice"][key] = json!(true);
        assert!(serde_json::from_value::<control::Request>(data).is_err());
    }
    for variant in 0..7 {
        let mut changed = original.clone();
        match variant {
            0 => changed["path"] = json!("empty"),
            1 => changed["cursor"] = json!("4".repeat(64)),
            2 => changed["entries"].as_array_mut().unwrap().truncate(1),
            3 => changed["entries"][0] = original["entries"][1].clone(),
            4 => changed["entries"].as_array_mut().unwrap().reverse(),
            5 => changed["entries"][0]["kind"] = json!("regular-file"),
            _ => changed["entries"][0]["name"] = json!(".env"),
        }
        assert!(f.call(request(changed)).await.is_err(), "{variant}");
    }
    let mut change = f.prepare(original.clone()).await;
    change["choice"] = withdraw();
    assert!(f.call(change).await.is_err());
    let mut revoke = f.prepare(withdraw()).await;
    revoke["choice"] = original;
    assert!(f.call(revoke).await.is_err());
    assert_eq!(f.status().await, old);
}

#[tokio::test]
async fn r986_vault_relock_expiration_and_revision_changes_retire_exact_decisions() {
    let f = Data::new();
    for wall in [true, false] {
        let old = f.prepare(f.scope("manual")).await;
        f.service.worker_sessions.directory_limits.expire(wall);
        assert!(f.call(old).await.is_err());
        assert_eq!(f.status().await["mode"], "plan");
    }
    let permit = f.prepare(withdraw()).await;
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(f.call(permit.clone()).await.is_err());
    assert!(f.call(json!({"type":"status"})).await.is_err());
    f.service.on_vault_unlocked();
    assert!(f.call(permit).await.is_err());
    for sql in [
        "UPDATE tasks SET revision=revision+1",
        "UPDATE runs SET coordinator_principal='foreign'",
        "UPDATE worktrees SET quarantined=1",
        "UPDATE grants SET revoked_at=1",
        "UPDATE tasks SET requested_scope_json='[]'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.approvedBy','other')",
        "UPDATE dispatches SET fenced_at=5",
        "UPDATE runs SET state='frozen'",
    ] {
        let f = Data::new();
        let approval = f.prepare(withdraw()).await;
        f.mutate(sql);
        assert!(f.call(approval).await.is_err(), "{sql}");
        assert!(f.call(json!({"type":"status"})).await.is_err(), "{sql}");
    }
}

#[tokio::test]
async fn r986_rejects_partial_approval_rollback_duplicate_journal_and_missing_event() {
    for sql in [
        "UPDATE settings SET value_json=(SELECT value_json FROM prior) WHERE key GLOB 'directory.plan.v1.*'",
        "DELETE FROM audit_log WHERE policy='directory.access.v1'",
        "UPDATE audit_log SET result='{}' WHERE policy='directory.access.v1'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='directory.access.v1'",
        "DELETE FROM events WHERE event_type='approval.directory_access'",
        "UPDATE events SET projection_json='{}' WHERE event_type='approval.directory_access'",
        "UPDATE settings SET value_json=(SELECT value_json FROM prior) WHERE key GLOB 'directory.plan.v1.*';
        DELETE FROM audit_log WHERE policy='directory.access.v1'",
    ] {
        let f=Data::new();
        f.mutate("CREATE TEMP TABLE prior AS SELECT value_json FROM settings WHERE key GLOB 'directory.plan.v1.*'");
        f.decide(f.scope("manual")).await;
        f.mutate(sql);
        assert!(f.call(json!({"type":"status"})).await.is_err(),"{sql}");
        assert!(!f.list(false,"manual").ok && !f.list(true,".").ok,"{sql}");
    }
}

#[tokio::test]
async fn r986_rejected_journal_or_final_assignment_change_rolls_back_all_scope_writes() {
    let f = Data::new();
    let prior = f.status().await;
    for action in [
        "SELECT RAISE(ABORT,'fail')",
        "UPDATE worktrees SET quarantined=1",
        "UPDATE tasks SET revision=revision+1",
        "UPDATE grants SET revoked_at=1",
        "UPDATE settings SET value_json='{}' WHERE key GLOB 'directory.plan.v1.*'",
    ] {
        let input = f.prepare(withdraw()).await;
        f.mutate(&format!(
            "CREATE TEMP TRIGGER failure AFTER INSERT ON audit_log
          WHEN NEW.policy='directory.access.v1' BEGIN {action}; END"
        ));
        assert!(f.call(input.clone()).await.is_err());
        f.mutate("DROP TRIGGER failure");
        assert_eq!(f.status().await, prior);
        assert!(f.list(false, ".").ok);
        assert!(f.call(input).await.is_err());
    }
    f.decide(withdraw()).await;
    assert!(!f.list(true, ".").ok);
}

#[tokio::test]
async fn r986_duplicate_confirms_serialize_and_partial_delivery_rechecks_after_commit() {
    let f = Data::new();
    let input = f.prepare(f.scope("manual")).await;
    let a = f.call(input.clone());
    let b = f.call(input.clone());
    let (x, y) = tokio::join!(a, b);
    assert_ne!(x.is_ok(), y.is_ok());
    let current = f.status().await;
    assert_eq!(current["mode"], "restricted");
    assert!(f.call(input).await.is_err());
    let actor = &f.worker;
    let page = f.list(false, "manual").result.unwrap();
    let request = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "release".into(),
        command: "domain.execute".into(),
        params: query("manual"),
    };
    let check = || {
        crate::orchestration::domain_replay::verify_live_release(
            &f.service,
            actor,
            &request,
            &page,
            f.service.vault_epoch(),
            || Ok(()),
        )
    };
    assert!(check().is_ok());
    let stop = f.prepare(withdraw()).await;
    drop(f.call(stop.clone()).await.unwrap());
    assert!(check().is_err());
    assert!(f.call(stop).await.is_err());
    let state = f.status().await;
    assert_eq!(state["mode"], "withdrawn");
    assert_ne!(state["receipt"], current["receipt"]);
}

fn directory_plan_rows(f: &Data) -> Vec<(String, String)> {
    f.service
        .with_store(|s| {
            let mut query = s
                .conn
                .prepare(
                    "SELECT key, value_json FROM settings
                      WHERE key GLOB 'directory.plan.v1.*' ORDER BY key",
                )
                .unwrap();
            let rows = query
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            Ok(rows)
        })
        .unwrap()
}

#[tokio::test]
async fn r986_no_plain_names_or_reusable_lease_in_history_and_no_grant_restored_from_backup() {
    let f = Data::new();
    let key = format!("directory.plan.v1.{}", f.base["taskId"].as_str().unwrap());
    let before = directory_plan_rows(&f);
    assert_eq!(before.len(), 3);
    let prior = f.scope("manual");
    let changed = f.decide(prior.clone()).await;
    f.decide(withdraw()).await;
    let destination = f.profile.path().join("copy.db");
    let after = directory_plan_rows(&f);
    assert_eq!(before.len(), after.len());
    let mut changed_keys = Vec::new();
    for ((old_key, old), (new_key, new)) in before.iter().zip(&after) {
        assert_eq!(old_key, new_key);
        if old != new {
            changed_keys.push(new_key);
        }
        if new_key == &key {
            let grant: Value = serde_json::from_str(new).unwrap();
            assert_eq!(grant["directoryLimitVersion"], 1);
            assert_eq!(grant["mark"].get("exact"), Some(&Value::Null));
        }
    }
    assert_eq!(changed_keys, [&key]);
    f.service
         .with_store(|s| {
             for sql in [
                 "SELECT group_concat(value_json) FROM settings WHERE key GLOB 'directory.plan.v1.*'",
                 "SELECT group_concat(result) FROM audit_log WHERE policy='directory.access.v1'",
                 "SELECT group_concat(projection_json) FROM events WHERE event_type='approval.directory_access'",
             ] {
                 let data: String = s.conn.query_row(sql, [], |r| r.get(0)).unwrap();
                 f.redacted(&json!(data));
                 assert!(!data.contains(prior["cursor"].as_str().unwrap()));
                 assert!(!data.contains(changed["review"].as_str().unwrap()));
             }
             let original: i64 = s.conn.query_row(
                 "SELECT count(*) FROM settings s,tasks t,runs r WHERE s.key='directory.plan.v1.'||t.id
                  AND t.id=?1 AND r.id=t.run_id
                  AND s.value_json=json_object('generation','g','run',t.run_id,'agent',t.agent_id,
                      'scope',t.requested_scope_json,'project',r.project_id,'base',r.base_ref,
                      'repo',r.pinned_repo_root,'commit',r.pinned_base_commit)",
                 [f.base["taskId"].as_str().unwrap()],
                 |r| r.get(0),
             ).unwrap();
             assert_eq!(original, 0);
             s.backup_to_path(&destination)
         })
         .unwrap();
    let db = rusqlite::Connection::open(&destination).unwrap();
    for sql in [
        "SELECT count(*) FROM settings WHERE key GLOB 'directory.plan.v1.*'",
        "SELECT count(*) FROM audit_log WHERE policy='directory.access.v1'",
    ] {
        assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
    assert_eq!(f.status().await["mode"], "withdrawn");
    let detached = AuthenticatedPrincipal::desktop_human("detached", now_ms());
    let events = f.service.execute(
        &detached,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            command: "events.since".into(),
            request_id: "outside".into(),
            params: json!({"generation":"g","afterSeq":"0"}),
        },
    );
    assert!(events.ok);
    let raw = events.result.unwrap().to_string();
    assert!(!raw.contains("approval.directory_access") && !raw.contains("directory.limit:"));
}

#[tokio::test]
async fn r986_restart_preserves_withdrawal_and_never_reenables_a_prior_approval_or_owner_token() {
    for stopped in [false, true] {
        let f = Data::new();
        f.decide(f.scope("manual")).await;
        let old = f.prepare(withdraw()).await;
        if stopped {
            f.decide(withdraw()).await;
        }
        let cmd = f.envelope(old);
        let Data {
            profile,
            service,
            worker,
            ..
        } = f;
        drop(service);
        let fresh = Arc::new(OrchestrationService::open_persistent(profile.path(), "g").unwrap());
        assert!(
            control::execute(fresh.clone(), "main", serde_json::from_value(cmd).unwrap())
                .await
                .is_err()
        );
        let count = fresh
            .with_store(|s| {
                Ok(s.conn
                    .query_row(
                        "SELECT count(*) FROM audit_log WHERE policy='directory.access.v1'",
                        [],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap())
            })
            .unwrap();
        assert_eq!(count, if stopped { 2 } else { 1 });
        let prior = fresh.execute(
            &worker,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "old".into(),
                command: "domain.execute".into(),
                params: query("manual"),
            },
        );
        assert!(!prior.ok);
    }
}
