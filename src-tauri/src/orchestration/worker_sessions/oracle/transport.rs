//! One POST on the selected route, plus at most one DELETE of the same
//! operation after an authorized cancellation. Dropping the socket alone
//! is not evidence that the remote Oracle transaction was closed.
use super::super::verified_http::{self, Endpoint};
use super::{Failure, Pin, Projection, Review, Scope, approved, protocol};
use Failure::{Revoked, Unconfirmed};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
type Result<T> = std::result::Result<T, Failure>;

fn current(review: &Review, stop: bool) -> Result<String> {
    if review.access.scope != Scope::OracleColumns {
        return Err(Revoked);
    }
    review.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, op.approval.as_ref()) {
        return Err(Revoked);
    }
    let store = owner.store_guard().map_err(|_| Revoked)?;
    if stop {
        op.verify_oracle_stop(&store)
    } else {
        op.verify_bound_receipt(&store, false)
    }
    .map_err(|_| Revoked)?;
    Ok(op.id.clone())
}

fn endpoint(pin: &Pin) -> Endpoint<'_> {
    Endpoint {
        ca_env: "TAOMNI_ORCH_ORACLE_CA_PEM",
        root: &pin.root_sha256,
        leaf: &pin.certificate_sha256,
    }
}

async fn run(
    review: &Review,
    stop: &CancellationToken,
    #[cfg(test)] notify: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<Projection> {
    let id = current(review, false)?;
    let target = &review.remote()?.source.target;
    let pin = approved(target)?;
    let sent = AtomicBool::new(false);
    let verify = |cancel| {
        if current(review, cancel)? == id {
            Ok(())
        } else {
            Err(Revoked)
        }
    };
    let fetched = {
        let read = verified_http::exchange(
            review,
            endpoint(pin),
            &sent,
            || verify(false),
            |token| protocol::request(target, &id, token, false),
            |s, v, h| protocol::headers(s, v, h, false),
        );
        #[cfg(test)]
        let read = async {
            if let Some(signal) = notify {
                tokio::select! {
                    result=read=>result,
                    _=async {
                        while !sent.load(Ordering::Acquire){ tokio::task::yield_now().await; }
                        let _=signal.send(());
                        std::future::pending::<()>().await;
                    }=>unreachable!(),
                }
            } else {
                read.await
            }
        };
        tokio::select! {biased;
            _=stop.cancelled()=>None,
            reply=timeout(Duration::from_secs(18),read)=>Some(reply),
        }
    };
    if stop.is_cancelled() || fetched.is_none() {
        if !sent.load(Ordering::Acquire) {
            return Err(Revoked);
        }
        let cancel = AtomicBool::new(false);
        let _ = timeout(
            Duration::from_secs(3),
            verified_http::cancel(
                review,
                endpoint(pin),
                &cancel,
                || verify(true),
                |token| protocol::request(target, &id, token, true),
                |s, v, h| protocol::headers(s, v, h, true).map(|_| ()),
            ),
        )
        .await;
        return Err(Unconfirmed);
    }
    let (length, body) = fetched.ok_or(Revoked)?.map_err(|_| {
        if sent.load(Ordering::Acquire) {
            Unconfirmed
        } else {
            Failure::Route
        }
    })??;
    verify(false)?;
    let value = protocol::result(target, &review.token, &id, length, &body)?;
    verify(false)?;
    Ok(Projection::OracleColumns(value))
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    run(
        &review,
        &stop,
        #[cfg(test)]
        None,
    )
    .await
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn cancel_probe(
    review: &Review,
    stop: &CancellationToken,
    notify: tokio::sync::oneshot::Sender<()>,
) -> Result<()> {
    run(review, stop, Some(notify)).await.map(|_| ())
}
