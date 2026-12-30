//! Interruptions and adversarial transitions exercise real state guards.
//! No browser or test server is needed for any of these tests.
use super::*;

#[tokio::test]
async fn r1046_directory_cancel_after_one_page_preserves_the_page_receipt_and_stops_selection() {
    let local = directory();
    let ids = sessions(&local, 5);
    let (offer, op) = ready(&local, &ids).await;
    let page = first(&local, &op);
    let cancel = json!({"type":"cancel","operationId":op});
    assert!(local.call(cancel.clone()).is_err());
    let mut other = body(&local, cancel.clone());
    other["type"] = json!("shareNames");
    assert!(local.owner(other).is_err());
    assert!(owner(&local, json!({"type":"cancel","operationId":ids[0]})).is_err());
    assert_eq!(owner(&local, cancel).unwrap()["status"], "revoked");
    let rows = history(&local);
    assert_eq!(rows[0]["state"], "revoked");
    assert_eq!(rows[0]["pagesReleased"], 1);
    assert!(!local.f.invoke(pick(&page, 0)).ok);
    assert!(!local.f.invoke(next(&page)).ok);
    assert!(owner(&local, approval(&offer)).is_err());
    private(&local, &rows);
}

#[tokio::test]
async fn r1046_directory_cursor_and_entry_are_not_portable_to_another_valid_approval() {
    let left = directory();
    let right = directory();
    let (_, a) = ready(&left, &sessions(&left, 3)).await;
    let (_, b) = ready(&right, &sessions(&right, 3)).await;
    let one = first(&left, &a);
    let two = first(&right, &b);
    for mut stale in [next(&one), pick(&one, 0)] {
        assert!(!right.f.invoke(stale.clone()).ok);
        stale["operationId"] = json!(b);
        assert!(!right.f.invoke(stale).ok);
    }
    assert!(right.f.invoke(pick(&two, 0)).ok);
    assert!(!right.f.invoke(next(&two)).ok);
    let last = left.f.invoke(next(&one)).result.unwrap();
    assert!(left.f.invoke(pick(&last, 0)).ok);
    assert!(!left.f.invoke(pick(&one, 0)).ok);
}

#[tokio::test]
async fn r1046_directory_replaced_lease_and_revoked_grant_cannot_continue_a_page() {
    let local = directory();
    let (_, op) = ready(&local, &sessions(&local, 3)).await;
    let page = first(&local, &op);
    let replacement = local.replace_lease();
    for params in [next(&page), pick(&page, 1)] {
        let attempted = handle_ipc_envelope(
            &local.f.owner,
            &local.f.owner.leases,
            &json!({"handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g",
              "instanceId":local.f.owner.instance_id(),"leaseToken":replacement.token,
              "capabilities":["cli",cli_pairing()]},
              "request":{"requestId":"b".repeat(64),"command":"domain.execute",
                "protocol":ORCHESTRATION_PROTOCOL_V1,"params":params}}),
            "cli",
        );
        assert!(!attempted.ok);
        assert!(!local.f.invoke(params).ok);
    }
    let other = directory();
    let (_, op) = ready(&other, &sessions(&other, 3)).await;
    let page = first(&other, &op);
    assert_eq!(
        other
            .f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                params![now_ms(), other.f.dispatch()]
            )
            .unwrap(),
        1
    );
    assert!(!other.f.invoke(next(&page)).ok);
    assert!(!other.f.invoke(pick(&page, 0)).ok);
    assert!(owner(&other, json!({"type":"list"})).is_err());
}

#[tokio::test]
async fn r1046_directory_bound_owner_change_clears_the_grant_without_hiding_history() {
    let mut local = directory();
    let ids = sessions(&local, 3);
    let (offer, op) = ready(&local, &ids).await;
    let page = first(&local, &op);
    assert!(local.f.owner.unsubscribe(&local.subscription));
    local.subscription = local.f.owner.subscribe("main").unwrap().subscription_id;
    assert!(!local.f.invoke(next(&page)).ok);
    assert!(!local.f.invoke(pick(&page, 0)).ok);
    assert!(!local.status(&op).ok);
    assert!(owner(&local, approval(&offer)).is_err());
    assert_eq!(history(&local)[0]["pagesReleased"], 1);
    assert_ne!(history(&local)[0]["state"], "consumed");
}

#[tokio::test]
async fn r1046_directory_unselected_tail_edits_aba_connections_and_missing_grants_block_get() {
    for mode in ["edit", "aba", "opened", "removed", "audit", "binding"] {
        let local = directory();
        let ids = sessions(&local, 3);
        let (_, op) = ready(&local, &ids).await;
        let page = first(&local, &op);
        match mode {
            "edit" | "aba" => {
                assert_eq!(
                    local
                        .core
                        .execute(
                            "UPDATE sessions SET name='secret-title' WHERE name='Dev · Example 2'",
                            []
                        )
                        .unwrap(),
                    1
                );
                if mode == "aba" {
                    assert_eq!(local.core.execute(
                        "UPDATE sessions SET name='Dev · Example 2' WHERE name='secret-title'",[]).unwrap(),1);
                }
            }
            "opened" => assert_eq!(
                local
                    .core
                    .execute(
                        "UPDATE sessions SET last_connected_at=1 WHERE name='Dev · Example 2'",
                        []
                    )
                    .unwrap(),
                1
            ),
            "removed" => assert_eq!(
                local
                    .core
                    .execute("DELETE FROM sessions WHERE name='Dev · Example 2'", [])
                    .unwrap(),
                1
            ),
            "audit" => assert_eq!(
                local
                    .f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
                        [&ids[2]]
                    )
                    .unwrap(),
                1
            ),
            "binding" => assert_eq!(
                local
                    .f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key='browser.profile.v1.'||?1",
                        [&ids[2]]
                    )
                    .unwrap(),
                1
            ),
            _ => unreachable!(),
        }
        assert!(!local.f.invoke(pick(&page, 0)).ok, "{mode}");
        assert!(!local.f.invoke(next(&page)).ok, "{mode}");
        assert_ne!(history(&local)[0]["state"], "consumed");
    }
}

#[tokio::test]
async fn r1046_directory_forged_page_journal_cannot_reopen_a_released_slot() {
    for query in [
        "DELETE FROM audit_log WHERE operation_id=?1",
        "UPDATE audit_log SET result=lower(hex(zeroblob(32))) WHERE operation_id=?1",
        "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
        "UPDATE audit_log SET decision='held' WHERE operation_id=?1",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
          SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1"
    ]{
        let local=directory();
        let (_,op)=ready(&local,&sessions(&local,3)).await;
        let page=first(&local,&op);
        let first_id=format!("directory.page.{op}.0");
        assert_eq!(local.f.owner.store_guard().unwrap().conn.execute(query,[first_id]).unwrap(),1);
        assert!(!local.f.invoke(list(&op)).ok);
        assert!(!local.f.invoke(pick(&page,0)).ok);
        assert!(!local.f.invoke(next(&page)).ok);
        assert_ne!(history(&local)[0]["state"],"consumed");
    }
}

#[tokio::test]
async fn r1046_directory_rejects_terminal_or_mutated_operation_and_cannot_cross_a_prior_scope() {
    for query in [
        "UPDATE worker_session_receipts SET state='expired' WHERE operation_id=?1",
        "UPDATE audit_log SET policy='worker.session.public-profiles.v1' WHERE operation_id=?1",
        "UPDATE audit_log SET result='reading' WHERE operation_id=?1",
        "INSERT OR REPLACE INTO worker_session_receipts
         SELECT operation_id,generation,task_id,dispatch_id,epoch,action,lower(hex(zeroblob(32))),
                state,started_at,updated_at,expires_at
         FROM worker_session_receipts WHERE operation_id=?1",
        "INSERT OR REPLACE INTO worker_session_receipts
         SELECT operation_id,generation,task_id,dispatch_id,epoch+1,action,target_digest,
                state,started_at,updated_at,expires_at
         FROM worker_session_receipts WHERE operation_id=?1",
    ] {
        let local = directory();
        let (_, op) = ready(&local, &sessions(&local, 3)).await;
        let page = first(&local, &op);
        assert_eq!(
            local
                .f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .execute(query, [&op])
                .unwrap(),
            1
        );
        assert!(!local.f.invoke(next(&page)).ok);
        assert!(!local.f.invoke(pick(&page, 1)).ok);
    }
}

#[tokio::test]
async fn r1046_directory_busy_editor_or_unconfirmed_vault_never_publishes_a_name() {
    let local = directory();
    let ids = sessions(&local, 3);
    let offer = owner(&local, planned(&ids)).unwrap();
    local.core.execute_batch("BEGIN IMMEDIATE;").unwrap();
    assert!(owner(&local, approval(&offer)).is_err());
    local.core.execute_batch("ROLLBACK;").unwrap();
    assert!(owner(&local, approval(&offer)).is_err());
    let (review, op) = ready(&local, &ids).await;
    let page = first(&local, &op);
    let live = local
        .f
        .owner
        .worker_sessions
        .find(local.f.dispatch())
        .unwrap()
        .unwrap();
    local.f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(live.stop.is_cancelled());
    assert!(live.data.lock().unwrap().is_none());
    assert!(!local.f.invoke(pick(&page, 0)).ok);
    assert!(!local.f.invoke(next(&page)).ok);
    assert!(owner(&local, approval(&review)).is_err());
    assert!(owner(&local, json!({"type":"history"})).is_err());
}

#[tokio::test]
async fn r1046_directory_disclosure_journal_survives_backup_without_replayable_identity() {
    let local = directory();
    let ids = sessions(&local, 3);
    let (view, op) = ready(&local, &ids).await;
    let page = first(&local, &op);
    let store = local.f.owner.store_guard().unwrap();
    private(
        &local,
        &serde_json::to_value(store.events_since("g", 0, 500).unwrap()).unwrap(),
    );
    let backup = local.f.temp.path().join("backup.db");
    store.backup_to_path(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    for marker in [
        "Dev · Example",
        "127.0.0.1:5173",
        view["review"].as_str().unwrap(),
        page["items"][0]["entry"].as_str().unwrap(),
        page["nextCursor"].as_str().unwrap(),
        &local.context,
    ] {
        assert!(!bytes.windows(marker.len()).any(|v| v == marker.as_bytes()));
    }
    let copy = Connection::open(backup).unwrap();
    recover(&store.conn, now_ms()).unwrap();
    for conn in [&copy, &store.conn] {
        let (state,policy):(String,String)=conn.query_row(
            "SELECT r.state,a.policy FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1 AND a.result=r.state",[&op],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(state, "revoked");
        assert_eq!(policy, POLICY);
        let (actor, result): (String, String) = conn
            .query_row(
                "SELECT actor,result FROM audit_log WHERE operation_id=?1",
                [format!("directory.page.{op}.0")],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(actor, "worker:cli");
        assert_eq!(result.len(), 64);
    }
    drop(store);
    assert!(!local.f.invoke(next(&page)).ok);
    assert!(!local.f.invoke(pick(&page, 0)).ok);
    assert!(owner(&local, approval(&view)).is_err());
}

fn simultaneous(local: &Local, params: [Value; 2]) -> Vec<OrchestrationResponse> {
    let gate = Arc::new(std::sync::Barrier::new(2));
    std::thread::scope(|scope| {
        let attempts=params.into_iter().map(|query|{
            let gate=gate.clone();
            let owner=local.f.owner.clone();
            let request=json!({"handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g",
                "instanceId":owner.instance_id(),"leaseToken":local.f.lease.token,"capabilities":["cli",cli_pairing()]},
                "request":{"requestId":fresh(),"command":"domain.execute",
                    "protocol":ORCHESTRATION_PROTOCOL_V1,"params":query}});
            scope.spawn(move||{
                gate.wait();
                handle_ipc_envelope(&owner,&owner.leases,&request,"cli")
            })
        }).collect::<Vec<_>>();
        attempts
            .into_iter()
            .map(|task| task.join().unwrap())
            .collect()
    })
}

#[tokio::test]
async fn r1046_directory_concurrent_pages_and_competing_choices_release_once() {
    let local = directory();
    let (_, op) = ready(&local, &sessions(&local, 3)).await;
    let replies = simultaneous(&local, [list(&op), list(&op)]);
    assert_eq!(replies.iter().filter(|reply| reply.ok).count(), 1);
    let page = replies.into_iter().find_map(|reply| reply.result).unwrap();
    private(&local, &page);
    assert_eq!(history(&local)[0]["pagesReleased"], 1);
    let claims = simultaneous(&local, [pick(&page, 0), pick(&page, 1)]);
    assert_eq!(claims.iter().filter(|reply| reply.ok).count(), 1);
    let result = claims.into_iter().find_map(|reply| reply.result).unwrap();
    assert!(matches!(
        result["profile"]["name"].as_str(),
        Some("Dev · Example 0" | "Dev · Example 1")
    ));
    assert_eq!(history(&local)[0]["state"], "consumed");
    assert!(!local.f.invoke(next(&page)).ok);
}

#[tokio::test]
async fn r1046_directory_database_failure_cannot_reissue_an_unconfirmed_page() {
    let local = directory();
    let (_, op) = ready(&local, &sessions(&local, 3)).await;
    // A synthetic fault changed the page witness during INSERT, then
    // verification rolled the transaction back. Memory must fail closed.
    let store = local.f.owner.store_guard().unwrap();
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER directory_rollback AFTER INSERT ON audit_log
         WHEN NEW.policy='worker.session.public-directory.page.v1'
         BEGIN UPDATE audit_log SET result='corrupt' WHERE id=NEW.id; END;",
        )
        .unwrap();
    drop(store);
    assert!(!local.f.invoke(list(&op)).ok);
    local
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER directory_rollback;")
        .unwrap();
    assert!(!local.f.invoke(list(&op)).ok);
    assert_ne!(history(&local)[0]["state"], "consumed");
    assert_eq!(history(&local)[0]["pagesReleased"], 0);
}
