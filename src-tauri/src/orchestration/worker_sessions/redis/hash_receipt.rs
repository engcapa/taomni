//! Bind every hash read to the original in-flight operation and its exact
//! main-window decision. No store lock is held over any network await.
use crate::orchestration::worker_sessions::{
    self, Failure::Revoked, Operation, OrchestrationStore, Review, Scope, denied, now_ms,
};

pub(in crate::orchestration::worker_sessions::redis) fn current(
    review: &Review,
) -> super::Result<()> {
    review.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, op.approval.as_ref()) || review.access.scope != Scope::RedisHashFlags {
        return Err(Revoked);
    }
    let store = owner.store_guard().map_err(|_| Revoked)?;
    op.verify_hash_receipt(&store, false).map_err(|_| Revoked)
}

impl Operation {
    pub(in crate::orchestration::worker_sessions) fn verify_hash_receipt(
        &self,
        store: &OrchestrationStore,
        ready: bool,
    ) -> worker_sessions::Result<()> {
        let review = &self.approval;
        let access = &review.access;
        if access.scope != Scope::RedisHashFlags {
            return Ok(());
        }
        if !review
            .remote()
            .map_err(|_| denied())?
            .hash_grant
            .as_ref()
            .is_some_and(|grant| grant.belongs_to(&self.id))
        {
            return Err(denied());
        }
        let now = now_ms();
        if self.stop.is_cancelled()
            || now >= self.expires
            || review.token.is_empty()
            || review.resource.scope() != access.scope
        {
            return Err(denied());
        }
        let state = if ready { "ready" } else { "reading" };
        let exact:bool=store.conn.query_row(
            "SELECT count(*)=1 AND count(CASE WHEN a.actor='desktop:main' AND a.policy=?2
             AND a.decision='confirmed' AND a.result=?3 AND a.created_at=r.started_at
             AND r.state=?3 AND r.generation=?4 AND r.task_id=?5 AND r.dispatch_id=?6 AND r.epoch=?7
             AND r.action=?8 AND r.target_digest=?9 AND r.expires_at=?10
             AND r.started_at<=r.updated_at AND r.updated_at<=?11 AND r.expires_at-r.started_at<=90000
             THEN 1 END)=1 FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1",
            rusqlite::params![self.id,access.scope.policy(),state,access.generation,access.task,access.dispatch,
                access.epoch,access.scope.action(),review.resource.digest(),self.expires,now],
            |row|row.get(0)
        ).map_err(|_|denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(())
    }
}
