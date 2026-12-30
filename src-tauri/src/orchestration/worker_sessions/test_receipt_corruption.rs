//! Exercise the SQL guard and the independent claim check in a disposable
//! fixture. Keep all schema constraints, audit fields and state unchanged.
use super::*;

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
        let count = self
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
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
