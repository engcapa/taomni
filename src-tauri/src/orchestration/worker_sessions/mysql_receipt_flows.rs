//! No socket, secret or native DB is required to establish which decision
//! may reach the production admission callback. Hosted TLS is separate.
use super::super::mysql_receipt::{Phase, permit};
use super::*;
use std::cell::Cell;

fn fixture(scope: Scope) -> Fixture {
    let mut target = if scope == Scope::MariaColumns {
        mariadb::example()
    } else {
        mysql::entry()
    };
    if scope == Scope::MysqlIndexes {
        target["mysqlIndexes"] = json!([{"name":"by_name","keyParts":2}]);
    }
    catalog::CATALOG.set(Some(json!([target]).to_string()));
    Fixture::setup(target, "synthetic-db-value")
}

const SCOPES: [Scope; 3] = [
    Scope::MysqlColumns,
    Scope::MysqlIndexes,
    Scope::MariaColumns,
];
fn allows(op: &Operation, phase: Phase) -> bool {
    let called = Cell::new(false);
    let result = permit(&op.approval, phase, || called.set(true));
    assert_eq!(result.is_ok(), called.get());
    called.get()
}
fn cancel(f: &Fixture, op: &Operation) -> Result<Value> {
    f.command(json!({"type":"cancel","operationId":op.id}))
}
fn shadow(f: &Fixture, table: &str, op: &Operation, change: &str) {
    assert!(matches!(
        table,
        "events" | "audit_log" | "worker_session_receipts"
    ));
    let s = f.owner.store_guard().unwrap();
    s.conn
        .execute_batch(&format!(
            "CREATE TEMP TABLE {table} AS SELECT * FROM main.{table}"
        ))
        .unwrap();
    assert_eq!(s.conn.execute(change, [&op.id]).unwrap(), 1);
}
fn restore(f: &Fixture, table: &str) {
    assert!(matches!(
        table,
        "events" | "audit_log" | "worker_session_receipts"
    ));
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(&format!("DROP TABLE temp.{table}"))
        .unwrap();
}

#[tokio::test]
async fn r3021_mysql_requires_original_live_review_and_separates_read_control_and_ready() {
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
        assert!(permit(&old, Phase::Read, || ()).is_err());
        let op = f.operation();
        assert!(permit(&old, Phase::Read, || ()).is_err());
        assert!(allows(&op, Phase::Read));
        assert!(!allows(&op, Phase::Control));
        assert_eq!(
            op.approval.remote().unwrap().selection_grant.is_some(),
            scope == Scope::MariaColumns
        );
        assert!(op.ensure_current().is_ok());
        if scope == Scope::MysqlColumns {
            op.publish(projection()).unwrap();
            assert!(!allows(&op, Phase::Read));
            assert!(!allows(&op, Phase::Control));
            assert!(op.ensure_current().is_ok());
            assert_eq!(cancel(&f, &op).unwrap()["status"], "revoked");
            assert!(!allows(&op, Phase::Control));
        }
    }
}

#[tokio::test]
async fn r3022_mysql_stops_without_owner_decision_never_open_an_authenticated_control() {
    for scope in SCOPES {
        let f = fixture(scope);
        let stopped = f.operation();
        stopped.cancel(); // worker revoke, not the main-window command
        assert!(!allows(&stopped, Phase::Read));
        assert!(!allows(&stopped, Phase::Control));
        assert!(cancel(&f, &stopped).is_err());
        stopped.finish("unconfirmed");
        let op = f.operation();
        assert_eq!(cancel(&f, &op).unwrap()["status"], "cancelling");
        assert!(op.stop.is_cancelled());
        assert!(!allows(&op, Phase::Read));
        assert!(allows(&op, Phase::Control));
        assert!(cancel(&f, &op).is_err());
        op.finish("cancelled");
        assert!(!allows(&op, Phase::Control));
    }
}

#[tokio::test]
async fn r3023_mysql_requires_the_complete_original_master_and_exact_start_event_before_cancel() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        for (table, change) in [
            (
                "worker_session_receipts",
                "UPDATE temp.worker_session_receipts SET target_digest=printf('%064d',1) WHERE operation_id=?1",
            ),
            (
                "audit_log",
                "UPDATE temp.audit_log SET actor='not-the-owner' WHERE operation_id=?1",
            ),
            (
                "audit_log",
                "INSERT INTO temp.audit_log SELECT * FROM temp.audit_log WHERE operation_id=?1",
            ),
            (
                "events",
                "UPDATE temp.events SET run_id=NULL WHERE event_type='domain.session.operation' AND json_extract(projection_json,'$.operationId')=?1",
            ),
            (
                "events",
                "UPDATE temp.events SET created_at=created_at+1 WHERE event_type='domain.session.operation' AND json_extract(projection_json,'$.operationId')=?1",
            ),
        ] {
            shadow(&f, table, &op, change);
            assert!(!allows(&op, Phase::Read));
            assert!(!allows(&op, Phase::Control));
            assert!(op.ensure_current().is_err());
            assert!(cancel(&f, &op).is_err());
            assert!(!op.stop.is_cancelled());
            restore(&f, table);
            assert!(allows(&op, Phase::Read));
        }
    }
}

#[tokio::test]
async fn r3024_mysql_owner_control_requires_the_exact_committed_stop_event_and_live_vault() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        assert_eq!(cancel(&f, &op).unwrap()["status"], "cancelling");
        for (table, change) in [
            (
                "audit_log",
                "UPDATE temp.audit_log SET result='reading' WHERE operation_id=?1",
            ),
            (
                "events",
                "UPDATE temp.events SET revision=revision+1 WHERE json_extract(projection_json,'$.operationId')=?1 AND json_extract(projection_json,'$.state')='cancelling'",
            ),
            (
                "events",
                "DELETE FROM temp.events WHERE json_extract(projection_json,'$.operationId')=?1 AND json_extract(projection_json,'$.state')='reading'",
            ),
        ] {
            shadow(&f, table, &op, change);
            assert!(!allows(&op, Phase::Control));
            restore(&f, table);
            assert!(allows(&op, Phase::Control));
        }
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!allows(&op, Phase::Control));
    }
}

#[tokio::test]
async fn r3025_mysql_refuses_live_worker_revocation_even_with_an_intact_pair_and_stop_event() {
    for scope in SCOPES {
        let f = fixture(scope);
        let op = f.operation();
        assert_eq!(cancel(&f, &op).unwrap()["status"], "cancelling");
        let s = f.owner.store_guard().unwrap();
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                    params![now_ms(), f.dispatch()]
                )
                .unwrap(),
            1
        );
        op.mysql_pair(&s, "cancelling").unwrap(); // history, not the live worker
        drop(s);
        assert!(!allows(&op, Phase::Control));
    }
}

#[tokio::test]
async fn r3022_no_automatic_control_future_and_no_route_poll_after_vault_lock() {
    for (scope, elapsed) in [(Scope::MysqlIndexes, false), (Scope::MariaColumns, true)] {
        let f = fixture(scope);
        let op = f.operation();
        mysql::receipt_checks::no_automatic_control(&op, elapsed).await;
    }
    let f = fixture(Scope::MysqlColumns);
    let op = f.operation();
    mysql::receipt_checks::refused_after_yield(&op, || {
        f.owner.on_vault_locked(now_ms()).unwrap();
    })
    .await;
}
