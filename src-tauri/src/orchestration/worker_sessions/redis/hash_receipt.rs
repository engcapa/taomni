//! Bind every hash read to the original in-flight operation and its exact
//! main-window decision. No store lock is held over any network await.
use crate::orchestration::worker_sessions::{Failure::Revoked, Review, Scope};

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
    op.verify_bound_receipt(&store, false).map_err(|_| Revoked)
}
