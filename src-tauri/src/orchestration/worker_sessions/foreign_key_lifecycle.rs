//! Only the original active, authorized operation can publish or claim.
use super::*;

#[tokio::test]
async fn r946_pg_foreign_key_mid_review_change_and_inflight_revocation_discard_stale_results() {
    let f = setup();
    let preview = f.review().unwrap();
    let approved = consent(&preview);
    let mut changed = selected();
    changed["foreignKey"]["constraintOid"] = json!(21003);
    catalog::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(f.command(json!({"type":"start","confirmed":true,"review":preview["review"],"acknowledgeForeignKey":approved})).is_err());
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let first = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":first.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(first.stop.is_cancelled());
    assert!(first.publish(sample(&first)).is_err());
    first.finish("unconfirmed");
    let old = f.operation();
    old.ensure_current().unwrap();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
            [&old.id],
        )
        .unwrap();
    assert!(old.ensure_current().is_err());
    assert!(old.publish(sample(&old)).is_err());
    old.finish("revoked");
    let current = f.operation();
    assert!(current.publish(sample(&first)).is_err());
    assert!(current.publish(sample(&old)).is_err());
    current.publish(sample(&current)).unwrap();
    current.ensure_current().unwrap();
    assert!(!f.invoke(claim(&old)).ok);
    assert!(f.invoke(claim(&current)).ok);
}

#[tokio::test]
async fn r946_pg_foreign_key_claim_rechecks_authority_session_credential_audit_and_exact_target() {
    for cause in [
        "catalog",
        "session",
        "vault",
        "credentials",
        "lease",
        "audit",
        "cancel",
    ] {
        let f = setup();
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match cause {
            "catalog" => {
                let mut row = selected();
                row["foreignKey"]["columns"]
                    .as_array_mut()
                    .unwrap()
                    .reverse();
                catalog::CATALOG.set(Some(json!([row]).to_string()));
            }
            "session" => {
                f.db.execute_batch("UPDATE sessions SET port=5444; UPDATE sessions SET port=5432;")
                    .unwrap()
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "credentials" => {
                f.vault.update(CREDENTIAL, "changed").unwrap();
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
            "audit" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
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
        assert!(op.ensure_current().is_err(), "{cause}");
        assert!(!f.invoke(claim(&op)).ok, "{cause}");
        if cause != "cancel" {
            op.finish("revoked");
        }
    }
}

#[tokio::test]
async fn r946_pg_foreign_key_restart_and_backup_close_authorized_and_ready_metadata() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        op.ensure_current().unwrap();
        let path = f.temp.path().join("snapshot.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let copy = Connection::open(path).unwrap();
        {
            let active = f.owner.store_guard().unwrap();
            recover(&active.conn, now_ms()).unwrap();
            recover(&active.conn, now_ms()).unwrap();
            for db in [&active.conn, &copy] {
                let row:(String,String,String)=db.query_row("SELECT state,policy,result FROM worker_session_receipts JOIN audit_log USING(operation_id) WHERE operation_id=?1",[&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                assert_eq!(row.0, if ready { "revoked" } else { "interrupted" });
                assert_eq!(row.1, "worker.session.postgres.foreign-key.v1");
                assert_eq!(row.2, row.0);
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
        if !ready {
            assert!(op.publish(sample(&op)).is_err());
        }
    }
}

#[tokio::test]
async fn r946_pg_foreign_key_parallel_reviews_cannot_replace_an_open_operation_or_spend_old_tickets()
 {
    let f = setup();
    let first = f.review().unwrap();
    let active = f.operation();
    assert!(
        f.owner
            .worker_sessions
            .take(
                f.dispatch(),
                &f.task,
                first["review"].as_str().unwrap(),
                f.owner.vault_epoch()
            )
            .is_err()
    );
    let second = f.review().unwrap();
    let pending = f
        .owner
        .worker_sessions
        .take(
            f.dispatch(),
            &f.task,
            second["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
        )
        .unwrap();
    let grant = serde_json::from_value(consent(&second)).unwrap();
    foreign_key::confirm(&f.owner, &pending, Some(&grant)).unwrap();
    let other = Operation::new(pending).unwrap();
    assert!(other.start(&f.owner).is_err());
    assert_ne!(active.id, other.id);
    assert!(Arc::ptr_eq(
        &active,
        &f.owner.worker_sessions.find(f.dispatch()).unwrap().unwrap()
    ));
    assert!(!f.invoke(claim(&other)).ok);
    active.publish(sample(&active)).unwrap();
    assert!(f.invoke(claim(&active)).ok);
    assert_eq!(f.history().as_array().unwrap().len(), 1);
}
