//! A signed score is an integer, not a retry or a permission to reconnect.
//! These fixtures exchange only synthetic projections with the in-process broker.
use super::*;

fn assert_private(payload: &Value, allow_scores: bool) {
    redacted(payload);
    let wire = payload.to_string();
    for marker in [
        "linux_fast",
        "mac_stable",
        "win_preview",
        "public_scores:",
        "score_reader",
        "targetRef",
        "scoreOwner",
        "build_metrics",
        "publicScoresTarget",
        "127.0.0.1",
    ] {
        assert!(!wire.contains(marker), "{marker}");
    }
    if !allow_scores {
        for marker in [
            "cedar",
            "alder",
            "elm",
            r#""scores":"#,
            r#""score":"#,
            "-2147483648",
        ] {
            assert!(!wire.contains(marker), "{marker}");
        }
    }
}

#[tokio::test]
async fn r1386_score_broker_returns_only_approved_alias_integer_pairs_once_after_correct_status() {
    let f = setup();
    let op = f.operation();
    for target in [
        changed("alias"),
        changed("name"),
        changed("instance"),
        changed("order"),
    ] {
        let changed: catalog::Target = serde_json::from_value(target).unwrap();
        assert!(
            op.publish(redis::scores::sample(
                &op.approval.token,
                &changed,
                &[1, 2, 3]
            ))
            .is_err()
        );
    }
    assert!(op.publish(Projection::Flag(true)).is_err());
    assert!(
        op.publish(redis::sample_set(&op.approval.token, &target(), &[1, 0, 1]))
            .is_err()
    );
    assert!(
        op.publish(redis::scores::sample("different", &target(), &[1, 2, 3]))
            .is_err()
    );
    for wrong in [vec![], vec![1, 2], vec![1, 2, 3, 4]] {
        assert!(
            op.publish(redis::scores::sample(&op.approval.token, &target(), &wrong))
                .is_err()
        );
    }
    op.publish(sample(&op)).unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    let list = f.invoke(json!({"action":"session.list"})).result.unwrap();
    assert_eq!(status["state"], "ready");
    assert_eq!(status["action"], REDIS_PUBLIC_SCORES);
    assert_eq!(list["items"], json!([status]));
    for value in [&status, &list, &f.history()] {
        assert_private(value, false);
    }
    for old in [
        REDIS_KEYS,
        REDIS_GET,
        REDIS_COUNTERS,
        REDIS_SET_MEMBERS,
        REDIS_HASH_FLAGS,
        "redis.zrange",
        "redis.zmscore",
    ] {
        assert!(!f.invoke(json!({"action":old,"operationId":op.id})).ok);
    }
    for field in [
        "key",
        "alias",
        "member",
        "members",
        "score",
        "route",
        "offset",
        "cursor",
        "limit",
        "command",
        "script",
        "view",
        "targetRef",
        "scoreOwner",
    ] {
        let mut forged = claim(&op);
        forged[field] = json!("choose");
        assert!(!f.invoke(forged).ok, "{field}");
    }
    assert!(
        !f.invoke(json!({"action":REDIS_PUBLIC_SCORES,"operationId":Uuid::new_v4().to_string()}))
            .ok
    );
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_private(&result, true);
    assert_eq!(
        result,
        json!({"action":REDIS_PUBLIC_SCORES,"operationId":op.id,"scores":[
        {"alias":"cedar","score":i32::MIN},{"alias":"alder","score":0},{"alias":"elm","score":i32::MAX}]})
    );
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    assert_private(&f.history(), false);
}

#[tokio::test]
async fn r1386_score_unsubscribe_rejects_replacement_before_and_after_publication() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        let original = op
            .approval
            .remote()
            .unwrap()
            .selection_grant
            .as_ref()
            .unwrap()
            .subscriber()
            .to_owned();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let replacement = f.owner.subscribe("main").unwrap();
        assert_ne!(replacement.subscription_id, original);
        op.ensure_current().unwrap();
        assert!(f.owner.unsubscribe_window(&original, "main"));
        assert!(op.ensure_current().is_err());
        if !ready {
            assert!(op.publish(sample(&op)).is_err());
        }
        assert!(
            !f.invoke(json!({"action":"session.get","operationId":op.id}))
                .ok
        );
        assert!(!f.invoke(claim(&op)).ok);
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[tokio::test]
async fn r1386_score_pending_stop_and_ready_withdrawal_do_not_allow_replay_or_reuse() {
    let f = setup();
    let pending = f.operation();
    let stop = |op: &Operation| {
        f.command(json!({"type":"cancel","operationId":op.id}))
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(stop(&pending), "cancelling");
    assert!(pending.publish(sample(&pending)).is_err());
    pending.finish("unconfirmed");
    assert!(!f.invoke(claim(&pending)).ok);
    let ready = f.operation();
    assert_ne!(ready.id, pending.id);
    assert!(ready.publish(sample(&pending)).is_err());
    ready.publish(sample(&ready)).unwrap();
    assert_eq!(stop(&ready), "revoked");
    assert!(!f.invoke(claim(&ready)).ok);
    assert_eq!(f.history()[0]["state"], "revoked");
    assert_private(&f.history(), false);
}

#[tokio::test]
async fn r1386_score_delivery_revalidates_instance_catalog_credential_session_lease_vault_and_audit()
 {
    for cause in [
        "instance",
        "name",
        "alias",
        "order",
        "key",
        "credential",
        "session_aba",
        "lease",
        "vault",
        "audit",
    ] {
        let f = setup();
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match cause {
            "credential" => {
                f.vault.update(CREDENTIAL, "changed").unwrap();
            }
            "session_aba" => {
                for port in [6380, 6379] {
                    assert_eq!(
                        f.db.execute(
                            "UPDATE sessions SET port=?2 WHERE id=?1",
                            params![SESSION, port]
                        )
                        .unwrap(),
                        1
                    );
                }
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
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "audit" => {
                let store = f.owner.store_guard().unwrap();
                assert_eq!(store.conn.execute("UPDATE audit_log SET policy='worker.session.redis.set-members.v1' WHERE operation_id=?1",[&op.id]).unwrap(),1);
            }
            edit => catalog::CATALOG.set(Some(json!([changed(edit)]).to_string())),
        }
        assert!(op.ensure_current().is_err(), "{cause}");
        assert!(!f.invoke(claim(&op)).ok, "{cause}");
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r1386_score_recovery_and_backup_preserve_redacted_decision_but_never_resume_content() {
    for published in [false, true] {
        let f = setup();
        let op = f.operation();
        if published {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("archive.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let archive = Connection::open(&path).unwrap();
        {
            let store = f.owner.store_guard().unwrap();
            recover(&store.conn, now_ms()).unwrap();
            for db in [&archive, &store.conn] {
                let(state,action,policy,result):(String,String,String,String)=db.query_row(
                    "SELECT w.state,w.action,a.policy,a.result FROM worker_session_receipts w JOIN audit_log a USING(operation_id) WHERE operation_id=?1",
                    [&op.id], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
                assert_eq!(state, if published { "revoked" } else { "interrupted" });
                assert_eq!(state, result);
                assert_eq!(action, REDIS_PUBLIC_SCORES);
                assert_eq!(policy, "worker.session.redis.public-scores.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}
