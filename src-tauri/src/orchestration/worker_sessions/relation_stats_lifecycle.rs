//! Exercise receipts, credential turnover, competing owner grants and
//! restart with typed snapshots. Live cancellation is hosted separately.
use super::*;

fn saved(f: &Fixture, view: &Value) -> Arc<Review> {
    f.owner
        .worker_sessions
        .take(
            f.dispatch(),
            &f.task,
            view["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
        )
        .unwrap()
}

#[tokio::test]
async fn r1056_pg_stats_parallel_approval_cannot_extend_or_substitute_the_live_snapshot() {
    let f = setup();
    let initial = f.review().unwrap();
    let request = saved(&f, &initial);
    assert!(Operation::new(request).unwrap().start(&f.owner).is_err());
    assert_eq!(f.history(), json!([]));

    let view = f.review().unwrap();
    let pending = saved(&f, &view);
    let a = serde_json::from_value(consent(&view)).unwrap();
    let accept = || relation_stats::confirm(&f.owner, &pending, Some(&a));
    assert_eq!(accept().unwrap(), Some(target().digest()));
    assert!(accept().is_err());
    assert!(f.owner.unsubscribe(view["statsOwner"].as_str().unwrap()));
    assert!(Operation::new(pending).unwrap().start(&f.owner).is_err());
    assert_eq!(f.history(), json!([]));

    let active = f.operation();
    let other = f.review().unwrap();
    let other_request = saved(&f, &other);
    let second = serde_json::from_value(consent(&other)).unwrap();
    relation_stats::confirm(&f.owner, &other_request, Some(&second)).unwrap();
    let proposed = Operation::new(other_request).unwrap();
    assert!(proposed.start(&f.owner).is_err());
    assert!(Arc::ptr_eq(
        &active,
        &f.owner.worker_sessions.find(f.dispatch()).unwrap().unwrap()
    ));
    assert!(active.publish(sample(&proposed)).is_err());
    active.publish(sample(&active)).unwrap();
    assert!(!f.invoke(claim(&proposed)).ok);
    assert_eq!(
        f.invoke(claim(&active)).result.unwrap(),
        expected(&active.id, true)
    );
    assert_eq!(f.history().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn r1056_pg_stats_replacement_during_review_stop_and_changed_audit_block_publication() {
    let f = setup();
    let review = f.review().unwrap();
    let mut changed = selected();
    changed["relationStats"]["fileNode"] = json!(19888);
    catalog::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(
        f.command(json!({"type":"start","review":review["review"],
        "confirmed":true,"acknowledgeRelationStats":consent(&review)}))
            .is_err()
    );
    assert_eq!(f.history(), json!([]));
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let pending = f.operation();
    let request = json!({"type":"cancel","operationId":pending.id});
    assert_eq!(f.command(request).unwrap()["status"], "cancelling");
    assert!(pending.stop.is_cancelled());
    assert!(pending.publish(sample(&pending)).is_err());
    pending.finish("unconfirmed");
    assert_eq!(f.history()[0]["state"], "unconfirmed");
    let old = f.operation();
    old.ensure_current().unwrap();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",
            [&old.id],
        )
        .unwrap();
    assert!(old.ensure_current().is_err());
    assert!(old.publish(sample(&old)).is_err());
    assert!(!f.invoke(claim(&old)).ok);
}

#[tokio::test]
async fn r1056_pg_stats_ready_estimate_rechecks_every_local_binding_before_claim() {
    for reason in [
        "catalog",
        "session_aba",
        "vault",
        "secret",
        "lease",
        "receipt",
        "audit",
        "cancel",
    ] {
        let f = setup();
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match reason {
            "catalog" => {
                let mut new = selected();
                new["relationStats"]["relationOid"] = json!(29091);
                catalog::CATALOG.set(Some(json!([new]).to_string()));
            }
            "session_aba" => {
                f.db.execute_batch("UPDATE sessions SET port=5444;UPDATE sessions SET port=5432;")
                    .unwrap()
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "secret" => {
                f.vault.update(CREDENTIAL, "rotated").unwrap();
            }
            "lease" => {
                let lease = &f.lease;
                f.owner
                    .leases
                    .issue(
                        lease.principal.clone(),
                        lease.role,
                        "g",
                        f.owner.instance_id(),
                        lease.run_id.clone(),
                        lease.dispatch_id.clone(),
                        lease.epoch,
                        "cli",
                        now_ms(),
                    )
                    .unwrap();
            }
            "receipt" => f.damage_ready_target(&op),
            "audit" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
                        [&op.id],
                    )
                    .unwrap();
            }
            _ => assert_eq!(
                f.command(json!({"type":"cancel","operationId":op.id}))
                    .unwrap()["status"],
                "revoked"
            ),
        }
        assert!(op.ensure_current().is_err(), "{reason}");
        assert!(!f.invoke(claim(&op)).ok, "{reason}");
        if reason != "cancel" {
            op.finish("revoked");
        }
    }
}

#[tokio::test]
async fn r1056_pg_stats_backup_and_recovery_revoke_ready_and_interrupt_reading_without_saved_estimates()
 {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        op.ensure_current().unwrap();
        let path = f.temp.path().join("stats-snapshot.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let copy = Connection::open(&path).unwrap();
        {
            let original = f.owner.store_guard().unwrap();
            recover(&original.conn, now_ms()).unwrap();
            recover(&original.conn, now_ms()).unwrap();
            for db in [&copy, &original.conn] {
                let (state, policy, result): (String, String, String) = db
                    .query_row(
                        "SELECT r.state,a.policy,a.result FROM worker_session_receipts r
                     JOIN audit_log a USING(operation_id) WHERE operation_id=?1",
                        [&op.id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .unwrap();
                assert_eq!(state, if ready { "revoked" } else { "interrupted" });
                assert_eq!(policy, "worker.session.postgres.relation-stats.v1");
                assert_eq!(state, result);
            }
        }
        assert!(op.ensure_current().is_err());
        if !ready {
            assert!(op.publish(sample(&op)).is_err());
        }
        assert!(!f.invoke(claim(&op)).ok);
    }
}
