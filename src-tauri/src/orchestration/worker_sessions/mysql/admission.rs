//! Poll a fresh connection only while its exact read or independently
//! authorized stop is live. No store/authority guard crosses an await.
use super::{Failure, Result, Review};
use crate::orchestration::worker_sessions::mysql_receipt::{Phase, permit};
use std::{
    future::{Future, poll_fn},
    pin::pin,
    task::Poll,
};

pub(super) fn current(review: &Review, phase: Phase) -> Result<()> {
    permit(review, phase, || ()).map_err(|_| Failure::Revoked)
}

pub(super) async fn pending<T>(
    review: &Review,
    phase: Phase,
    future: impl Future<Output = T>,
) -> Result<T> {
    let mut f = pin!(future);
    poll_fn(|cx| match permit(review, phase, || f.as_mut().poll(cx)) {
        Ok(p) => p.map(Ok),
        Err(_) => Poll::Ready(Err(Failure::Revoked)),
    })
    .await
}
