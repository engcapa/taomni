//! Local revocation and portable recovery never deliver the old flags.
use super::*;
use crate::orchestration::worker_sessions::tests::test_receipt_corruption::corrupt;

#[tokio::test]
async fn r886_set_claim_rechecks_catalog_epoch_secret_session_aba_viewer_and_original_receipt() {
    for cause in [
        "order",
        "member",
        "server",
        "credential",
        "session_aba",
        "audit",
        "policy",
        "digest",
        "lease",
        "lock",
        "cancel",
    ] {
        let f = setup();
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match cause {
            "order" | "member" | "server" => {
                let mut changed = selected();
                match cause {
                    "server" => changed["redis"]["runId"] = json!("d".repeat(40)),
                    "member" => {
                        changed["redis"]["publicSet"]["members"][0] = json!("international")
                    }
                    _ => changed["redis"]["publicSet"]["members"]
                        .as_array_mut()
                        .unwrap()
                        .reverse(),
                }
                catalog::CATALOG.set(Some(json!([changed]).to_string()));
            }
            "credential" => {
                f.vault.update(CREDENTIAL, "changed").unwrap();
            }
            "session_aba" => {
                f.db.execute("UPDATE sessions SET port=6380 WHERE id=?1", [SESSION])
                    .unwrap();
                f.db.execute("UPDATE sessions SET port=6379 WHERE id=?1", [SESSION])
                    .unwrap();
            }
            "audit" | "policy" => {
                let sql = if cause == "audit" {
                    "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1"
                } else {
                    "UPDATE audit_log SET policy='worker.session.redis.hash-flags.v1' WHERE operation_id=?1"
                };
                assert_eq!(
                    f.owner
                        .store_guard()
                        .unwrap()
                        .conn
                        .execute(sql, [&op.id])
                        .unwrap(),
                    1
                );
            }
            "digest" => {
                // First prove that even a valid state transition cannot
                // modify the target. Then simulate an already-corrupt row
                // in this disposable store, without disabling the guard.
                let different = "0".repeat(64);
                let err = f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE worker_session_receipts SET state='revoked',target_digest=?2
                      WHERE operation_id=?1 AND state='ready'",
                        [&op.id, &different],
                    )
                    .unwrap_err();
                assert!(err.to_string().contains("stale worker session"));
                op.ensure_current().unwrap();
                let store = f.owner.store_guard().unwrap();
                let changed = corrupt(
                    &store.conn,
                    "INSERT OR REPLACE INTO worker_session_receipts
                        (operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,
                         state,started_at,updated_at,expires_at)
                     SELECT operation_id,generation,task_id,dispatch_id,epoch,action,?2,
                         state,started_at,updated_at,expires_at FROM worker_session_receipts
                      WHERE operation_id=?1 AND state='ready' AND target_digest<>?2",
                    [&op.id, &different],
                )
                .unwrap();
                assert_eq!(changed, 1);
            }
            "lease" => {
                let old = &f.lease;
                f.owner
                    .leases
                    .issue(
                        old.principal.clone(),
                        old.role,
                        "g",
                        f.owner.instance_id(),
                        old.run_id.clone(),
                        old.dispatch_id.clone(),
                        old.epoch,
                        "cli",
                        now_ms(),
                    )
                    .unwrap();
            }
            "cancel" => assert_eq!(
                f.command(json!({"type":"cancel","operationId":op.id}))
                    .unwrap()["status"],
                "revoked"
            ),
            _ => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
        }
        assert!(op.ensure_current().is_err(), "{cause}");
        assert!(
            !f.invoke(json!({"action":REDIS_SET_MEMBERS,"operationId":op.id}))
                .ok,
            "{cause}"
        );
        if cause != "cancel" {
            op.finish("revoked");
        }
    }
}

#[tokio::test]
async fn r886_set_cancellation_or_changed_owner_before_publication_cannot_release_any_partial_result()
 {
    let f = setup();
    let cancelled = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":cancelled.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(cancelled.publish(sample(&cancelled)).is_err());
    cancelled.finish("unconfirmed");
    let changed = f.operation();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
            [&changed.id],
        )
        .unwrap();
    assert!(changed.publish(sample(&changed)).is_err());
    changed.finish("revoked");
    let current = f.operation();
    assert_ne!(changed.id, current.id);
    assert!(current.publish(sample(&cancelled)).is_err());
    assert!(current.publish(sample(&changed)).is_err());
    current.publish(sample(&current)).unwrap();
    assert!(
        !f.invoke(json!({"action":REDIS_SET_MEMBERS,"operationId":changed.id}))
            .ok
    );
    assert!(
        f.invoke(json!({"action":REDIS_SET_MEMBERS,"operationId":current.id}))
            .ok
    );
}

#[tokio::test]
async fn r886_offline_recovery_and_portable_backup_keep_only_interrupted_or_revoked_set_receipts() {
    for ready in [true, false] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("backup.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let copy = Connection::open(&path).unwrap();
        {
            let live = f.owner.store_guard().unwrap();
            recover(&live.conn, now_ms()).unwrap();
            recover(&live.conn, now_ms()).unwrap();
            for db in [&live.conn, &copy] {
                let (state,policy,result):(String,String,String)=db.query_row(
                    "SELECT state,policy,result FROM worker_session_receipts JOIN audit_log USING(operation_id) WHERE operation_id=?1",
                    [&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                assert_eq!(state, if ready { "revoked" } else { "interrupted" });
                assert_eq!(policy, "worker.session.redis.set-members.v1");
                assert_eq!(result, state);
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(
            !f.invoke(json!({"action":REDIS_SET_MEMBERS,"operationId":op.id}))
                .ok
        );
        if !ready {
            assert!(op.publish(sample(&op)).is_err());
        }
    }
}
