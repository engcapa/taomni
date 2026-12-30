//! One POST on the selected route, plus at most one DELETE of the same
//! operation after an authorized cancellation. Dropping the socket alone
//! is not evidence that the remote read finished.
use super::verified_http::{self, Endpoint};
use super::{Failure, Projection, Review, Scope, catalog::Target};
use Failure::{Revoked, Unconfirmed};
use axum::body::Body;
use hyper::{HeaderMap, Request, StatusCode, Version};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
type Result<T> = std::result::Result<T, Failure>;

pub(super) struct Service<'a> {
    pub scope: Scope,
    pub endpoint: Endpoint<'a>,
    pub request: fn(&Target, &str, &str, bool) -> Result<Request<Body>>,
    pub headers: fn(StatusCode, Version, &HeaderMap, bool) -> Result<usize>,
    pub finish: fn(&Target, &str, &str, usize, &[u8]) -> Result<Projection>,
}
impl Service<'_> {
    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint {
            ca_env: self.endpoint.ca_env,
            root: self.endpoint.root,
            leaf: self.endpoint.leaf,
        }
    }
}
fn current(review: &Review, scope: Scope, stop: bool) -> Result<String> {
    if review.access.scope != scope {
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
        match scope {
            Scope::OracleColumns => op.verify_oracle_stop(&store),
            Scope::HbaseFlags => op.verify_hbase_flags_stop(&store),
            _ => return Err(Revoked),
        }
    } else {
        op.verify_bound_receipt(&store, false)
    }
    .map_err(|_| Revoked)?;
    Ok(op.id.clone())
}

pub(super) async fn run(
    service: Service<'_>,
    review: &Review,
    stop: &CancellationToken,
    #[cfg(test)] notify: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<Projection> {
    let id = current(review, service.scope, false)?;
    let target = &review.remote()?.source.target;
    let sent = AtomicBool::new(false);
    let verify = |cancel| {
        if current(review, service.scope, cancel)? == id {
            Ok(())
        } else {
            Err(Revoked)
        }
    };
    let fetched = {
        let read = verified_http::exchange(
            review,
            service.endpoint(),
            &sent,
            || verify(false),
            |token| (service.request)(target, &id, token, false),
            |s, v, h| (service.headers)(s, v, h, false),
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
                service.endpoint(),
                &cancel,
                || verify(true),
                |token| (service.request)(target, &id, token, true),
                |s, v, h| (service.headers)(s, v, h, true).map(|_| ()),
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
    let value = (service.finish)(target, &review.token, &id, length, &body)?;
    verify(false)?;
    Ok(value)
}
