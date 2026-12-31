//! Exercise the SQL guard and the independent claim check in a disposable
//! database. A simulated damaged read must be tested even when the
//! corresponding write is rejected before it could change a row.
use super::*;

/// First check the actual guard. To model a damaged backup, repeat only
/// that mutation in this disposable store, restoring both guards before
/// passing the affected row back to any application path.
pub(super) fn corrupt<P: rusqlite::Params + Copy>(
    db: &rusqlite::Connection,
    statement: &str,
    bindings: P,
) -> rusqlite::Result<usize> {
    let message = if statement.starts_with("INSERT OR REPLACE INTO worker_session_receipts") {
        "invalid worker session start"
    } else if statement.starts_with("DELETE FROM worker_session_receipts") {
        "retain worker session"
    } else {
        return db.execute(statement, bindings);
    };
    let rejection = db.execute(statement, bindings).unwrap_err();
    assert!(rejection.to_string().contains(message), "{rejection}");
    let definition = |name: &str| -> rusqlite::Result<String> {
        db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name=?1",
            [name],
            |row| row.get(0),
        )
    };
    let start = definition("begin_worker_session")?;
    let keep = definition("retain_worker_session")?;
    db.execute_batch(
        "SAVEPOINT simulate_damaged_receipt;
        DROP TRIGGER begin_worker_session; DROP TRIGGER retain_worker_session;",
    )?;
    let changed = db.execute(statement, bindings);
    db.execute_batch(&start)?;
    db.execute_batch(&keep)?;
    db.execute_batch("RELEASE simulate_damaged_receipt")?;
    assert_eq!(definition("begin_worker_session")?, start);
    assert_eq!(definition("retain_worker_session")?, keep);
    changed
}

impl Fixture {
    pub(super) fn damage_ready_target(&self, op: &Operation) {
        let changed = "0".repeat(64);
        let err = self
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE worker_session_receipts SET state='revoked',target_digest=?2
             WHERE operation_id=?1 AND state='ready'",
                [&op.id, &changed],
            )
            .unwrap_err();
        assert!(err.to_string().contains("stale worker session"));
        op.ensure_current().unwrap();
        // Model a receipt that was already corrupt when the owner read it.
        let count = corrupt(
            &self.owner.store_guard().unwrap().conn,
            "INSERT OR REPLACE INTO worker_session_receipts
                (operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,
                 state,started_at,updated_at,expires_at)
             SELECT operation_id,generation,task_id,dispatch_id,epoch,action,?2,
                 state,started_at,updated_at,expires_at FROM worker_session_receipts
             WHERE operation_id=?1 AND state='ready' AND target_digest<>?2",
            [&op.id, &changed],
        )
        .unwrap();
        assert_eq!(count, 1);
    }
}
