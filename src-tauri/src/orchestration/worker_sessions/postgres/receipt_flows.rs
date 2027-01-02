//! Exercise the local Linux desktop/worker entry points and the transport's
//! preflight. No socket, PostgreSQL instance or external credential is used.
use super::*;

const SCOPES: [Scope; 2] = [Scope::PostgresColumns, Scope::PostgresIndexes];

fn fixture(scope: Scope) -> Fixture {
    if scope == Scope::PostgresColumns {
        return Fixture::new();
    }
    assert_eq!(scope, Scope::PostgresIndexes);
    let mut row = entry();
    row["indexes"] = json!(["by_name"]);
    catalog::CATALOG.set(Some(json!([row]).to_string()));
    Fixture::setup(row, "synthetic-db-value")
}

fn result(op: &Operation) -> Projection {
    if op.approval.access.scope == Scope::PostgresColumns {
        return projection();
    }
    let target = &op.approval.remote().unwrap().source.target;
    Projection::Indexes(vec![
        indexes::Index::btree(
            target,
            0,
            "by_name".into(),
            1,
            vec!["name".into()],
            false,
            false,
        )
        .unwrap(),
    ])
}

fn observe(f: &Fixture, op: &Operation, expected: Option<&str>) {
    for (request, list) in [
        (json!({"action":"session.list"}), true),
        (json!({"action":"session.get","operationId":op.id}), false),
    ] {
        let r = f.invoke(request);
        if let Some(state) = expected {
            assert!(r.ok);
            let body = r.result.unwrap();
            let item = if list { &body["items"][0] } else { &body };
            assert_eq!(item["operationId"], op.id);
            assert_eq!(item["state"], state);
            assert_eq!(item["action"], op.approval.access.scope.action());
            redacted(&body);
        } else {
            assert!(!r.ok);
            assert!(r.result.is_none());
        }
    }
}

fn claim(f: &Fixture, op: &Operation) -> OrchestrationResponse {
    f.invoke(json!({"action":op.approval.access.scope.action(),"operationId":op.id}))
}

// Shadow only this connection's read projection. Leave the genuine schema,
// triggers and original evidence untouched. No outer test transaction may
// mask a product failure by rejecting its own independent transaction.
fn shadow(f: &Fixture, table: &str, op: &Operation, change: &str) {
    assert!(matches!(table, "worker_session_receipts" | "audit_log"));
    let store = f.owner.store_guard().unwrap();
    store
        .conn
        .execute_batch(&format!(
            "CREATE TEMP TABLE {table} AS SELECT * FROM main.{table}"
        ))
        .unwrap();
    assert_eq!(store.conn.execute(change, [&op.id]).unwrap(), 1);
}

fn restore(f: &Fixture, table: &str) {
    assert!(matches!(table, "worker_session_receipts" | "audit_log"));
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(&format!("DROP TABLE temp.{table}"))
        .unwrap();
}

#[tokio::test]
async fn r2991_postgres_only_the_original_active_review_can_start_a_fixed_read() {
    for scope in SCOPES {
        let f = fixture(scope);
        let shown = f.review().unwrap();
        let old = f
            .owner
            .worker_sessions
            .take(
                f.dispatch(),
                &f.task,
                shown["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
            )
            .unwrap();
        assert!(postgres::current(&old).is_err());
        let op = f.operation();
        assert!(!scope.bound_selection());
        assert!(op.approval.remote().unwrap().selection_grant.is_none());
        assert!(postgres::current(&old).is_err());
        postgres::current(&op.approval).unwrap();
        op.ensure_current().unwrap();
        observe(&f, &op, Some("reading"));
        op.publish(result(&op)).unwrap();
        assert!(postgres::current(&op.approval).is_err());
        op.ensure_current().unwrap();
        observe(&f, &op, Some("ready"));
        assert!(claim(&f, &op).ok);
        assert!(!claim(&f, &op).ok);
        assert_eq!(f.history()[0]["state"], "consumed");
    }
    for scope in [Scope::PostgresForeignKey, Scope::PostgresStats] {
        assert!(scope.bound_selection());
        assert!(!scope.simple_postgres_catalog());
    }
}

#[tokio::test]
async fn r2992_postgres_each_live_read_and_publication_needs_exactly_one_original_audit() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        for change in [
            "DELETE FROM temp.audit_log WHERE operation_id=?1",
            "INSERT INTO temp.audit_log SELECT * FROM temp.audit_log WHERE operation_id=?1",
            "UPDATE temp.audit_log SET actor='desktop:other' WHERE operation_id=?1",
            "UPDATE temp.audit_log SET policy=CASE policy WHEN 'worker.session.postgres.v1'
             THEN 'worker.session.postgres.indexes.v1' ELSE 'worker.session.postgres.v1' END WHERE operation_id=?1",
            "UPDATE temp.audit_log SET decision='denied' WHERE operation_id=?1",
            "UPDATE temp.audit_log SET result='ready' WHERE operation_id=?1",
            "UPDATE temp.audit_log SET created_at=created_at+1 WHERE operation_id=?1",
        ] {
            shadow(&f, "audit_log", &op, change);
            assert!(postgres::current(&op.approval).is_err(), "{change}");
            assert!(op.ensure_current().is_err(), "{change}");
            assert!(op.publish(result(&op)).is_err(), "{change}");
            observe(&f, &op, None);
            assert!(op.data.lock().unwrap().is_none());
            restore(&f, "audit_log");
            postgres::current(&op.approval).unwrap();
            observe(&f, &op, Some("reading"));
        }
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r2993_postgres_corrupt_task_target_or_deadline_does_not_replace_a_worker_receipt() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        let err = f.owner.store_guard().unwrap().conn.execute(
            "UPDATE main.worker_session_receipts SET target_digest=printf('%064d',1) WHERE operation_id=?1",
            [&op.id]).unwrap_err();
        assert!(err.to_string().contains("stale worker session"));
        for change in [
            "DELETE FROM temp.worker_session_receipts WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET task_id='other' WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET dispatch_id='other' WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET generation='other' WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET epoch=epoch+1 WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET action='db.postgres.foreign_key' WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET target_digest=printf('%064d',1) WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET expires_at=expires_at+1 WHERE operation_id=?1",
            "UPDATE temp.worker_session_receipts SET updated_at=expires_at+1 WHERE operation_id=?1",
        ] {
            shadow(&f, "worker_session_receipts", &op, change);
            assert!(postgres::current(&op.approval).is_err(), "{change}");
            assert!(op.ensure_current().is_err(), "{change}");
            assert!(op.publish(result(&op)).is_err(), "{change}");
            observe(&f, &op, None);
            restore(&f, "worker_session_receipts");
            postgres::current(&op.approval).unwrap();
        }
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r2994_postgres_ready_results_and_worker_status_fail_closed_without_consuming_them() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        op.publish(result(&op)).unwrap();
        for change in [
            "DELETE FROM temp.audit_log WHERE operation_id=?1",
            "UPDATE temp.audit_log SET result='reading' WHERE operation_id=?1",
            "INSERT INTO temp.audit_log SELECT * FROM temp.audit_log WHERE operation_id=?1",
        ] {
            shadow(&f, "audit_log", &op, change);
            assert!(op.ensure_current().is_err());
            observe(&f, &op, None);
            let rejected = claim(&f, &op);
            assert!(!rejected.ok);
            assert!(rejected.result.is_none());
            assert!(op.data.lock().unwrap().is_some());
            restore(&f, "audit_log");
            observe(&f, &op, Some("ready"));
        }
        assert!(claim(&f, &op).ok);
        assert!(!claim(&f, &op).ok);
    }
}

#[tokio::test]
async fn r2995_postgres_owner_revocation_still_stops_further_reads_without_a_new_grant() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        postgres::current(&op.approval).unwrap();
        assert_eq!(
            f.command(json!({"type":"cancel","operationId":op.id}))
                .unwrap()["status"],
            "cancelling"
        );
        assert!(op.stop.is_cancelled());
        assert!(postgres::current(&op.approval).is_err());
        assert!(op.publish(result(&op)).is_err());
        assert!(!claim(&f, &op).ok);
        op.finish("cancelled");
        assert_eq!(f.history()[0]["state"], "cancelled");
    }
}

#[tokio::test]
async fn r2995_postgres_rechecks_live_authority_after_waiting_for_the_review_reader() {
    // Simulate loss between a successful precheck and the credential
    // boundary. Neither the stop token nor either original SQL row changes.
    for scope in SCOPES {
        for rotate_lease in [false, true] {
            let f = fixture(scope);
            let op = f.operation();
            let review = &op.approval;
            review.check().unwrap();
            if rotate_lease {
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
            } else {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                        params![now_ms(), f.dispatch()],
                    )
                    .unwrap();
            }
            assert!(!op.stop.is_cancelled());
            {
                let store = f.owner.store_guard().unwrap();
                // Prove that the otherwise exact *historical* pair still
                // passes. It is not a substitute for the current worker.
                op.verify_bound_receipt(&store, false).unwrap();
            }
            {
                let reader = review.gate.lock().unwrap();
                assert!(postgres::receipt_current(review, &reader, None).is_err());
            }
            assert!(postgres::current(review).is_err());
            assert!(op.ensure_current().is_err());
            assert!(op.publish(result(&op)).is_err());
            observe(&f, &op, None);
            op.finish("revoked");
        }
    }
}
