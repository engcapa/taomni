//! One validated read-only transaction on the original route. The caller supplies
//! a product-specific response decoder and exact persisted action. No fallback.
use super::{
    Failure, Projection, Review, Scope,
    catalog::Target,
    hive_columns::Field,
    hive_query::Query,
    verified_http::{self, Endpoint},
};
use Failure::{Failed, Permissions, Revoked, Unconfirmed};
use axum::body::Body;
use hyper::{HeaderMap, Request, StatusCode, Version};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

fn current(scope: Scope, review: &Review, cancelling: bool) -> Result<()> {
    if review.access.scope != scope || !matches!(scope, Scope::TrinoColumns | Scope::PrestoColumns)
    {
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
    if cancelling {
        match scope {
            Scope::TrinoColumns => op.verify_trino_stop(&store),
            Scope::PrestoColumns => op.verify_presto_stop(&store),
            _ => return Err(Revoked),
        }
    } else {
        op.verify_bound_receipt(&store, false)
    }
    .map_err(|_| Revoked)
}
pub(super) enum Step<'a, P> {
    Start(Query, Option<Uuid>, Uuid),
    Next(&'a P),
    Delete(&'a P),
}

type Rows = Vec<Vec<String>>;
type Parse<P, S, H> = fn(&mut P, &Target, Query, &mut S, H, &[u8]) -> Result<bool>;
type Login<P> = fn(&Target, Step<'_, P>, &str) -> Result<Request<Body>>;

/// P, S and H refer to one product's page chain, encountered query IDs and
/// checked headers. Keeping the types coupled prevents cross-decoding pages.
pub(super) struct Adapter<P, S, H> {
    pub scope: Scope,
    pub max_pages: usize,
    pub endpoint: fn(&Target) -> Result<Endpoint<'_>>,
    pub request: Login<P>,
    pub headers: fn(StatusCode, Version, &HeaderMap, bool) -> Result<H>,
    pub path: fn(&P) -> Option<&str>,
    pub page: Parse<P, S, H>,
    pub finish: fn(P) -> Result<(Option<Uuid>, Rows)>,
    pub fields: fn(&Target, Uuid, Rows) -> Result<Vec<Field>>,
    pub grants: fn(Query, &Target, Uuid, &[Vec<String>]) -> Result<()>,
    pub project: fn(&str, &Target, Vec<Field>) -> Result<Projection>,
}
struct Session<'a, P, S, H> {
    api: Adapter<P, S, H>,
    review: &'a Review,
    stop: &'a CancellationToken,
    deadline: Instant,
    seen: S,
    transaction: Option<Uuid>,
    #[cfg(test)]
    pause: Option<tokio::sync::oneshot::Sender<()>>,
    #[cfg(test)]
    delete_ack: bool,
}
struct Reply {
    rows: Vec<Vec<String>>,
    witness: Uuid,
}
impl<'a, P: Default + Send + Sync, S: Default + Send + Sync, H: Send + Sync> Session<'a, P, S, H> {
    fn new(api: Adapter<P, S, H>, review: &'a Review, stop: &'a CancellationToken) -> Self {
        Self {
            api,
            review,
            stop,
            deadline: Instant::now() + Duration::from_secs(16),
            seen: S::default(),
            transaction: None,
            #[cfg(test)]
            pause: None,
            #[cfg(test)]
            delete_ack: false,
        }
    }

    // This exact, already authenticated cursor is the only possible DELETE
    // target. A 204 result is receipt, never proof of a stopped query.
    async fn delete(&self, pages: &P) -> Result<()> {
        if !self.stop.is_cancelled() || (self.api.path)(pages).is_none() {
            return Err(Revoked);
        }
        current(self.api.scope, self.review, true)?;
        let review = self.review;
        let t = &review.remote()?.source.target;
        let sent = AtomicBool::new(false);
        let call = verified_http::cancel(
            self.review,
            (self.api.endpoint)(t)?,
            &sent,
            || current(self.api.scope, self.review, true),
            |password| (self.api.request)(t, Step::Delete(pages), password),
            |status, version, h| (self.api.headers)(status, version, h, true).map(|_| ()),
        );
        timeout_at(
            self.deadline.min(Instant::now() + Duration::from_secs(2)),
            call,
        )
        .await
        .map_err(|_| Unconfirmed)?
    }

    async fn statement(&mut self, query: Query, cancelling: bool) -> Result<Reply> {
        if cancelling && (query != Query::Rollback || !self.stop.is_cancelled()) {
            return Err(Revoked);
        }
        let review = self.review;
        let t = &review.remote()?.source.target;
        let witness = Uuid::new_v4();
        let mut pages = P::default();
        let sent = AtomicBool::new(false);
        let tx = self.transaction;
        for _ in 0..self.api.max_pages {
            if Instant::now() >= self.deadline {
                return Err(Unconfirmed);
            }
            let call = verified_http::exchange(
                self.review,
                (self.api.endpoint)(t)?,
                &sent,
                || current(self.api.scope, self.review, cancelling),
                |password| {
                    let step = if (self.api.path)(&pages).is_some() {
                        Step::Next(&pages)
                    } else {
                        Step::Start(query, tx, witness)
                    };
                    (self.api.request)(t, step, password)
                },
                |status, version, h| (self.api.headers)(status, version, h, false),
            );
            let packet = tokio::select! {
                biased;
                _=self.stop.cancelled(),if !cancelling=>None,
                reply=timeout_at(self.deadline,call)=>Some(reply.map_err(|_|Unconfirmed)?),
            };
            if !cancelling && (packet.is_none() || self.stop.is_cancelled()) {
                if (self.api.path)(&pages).is_some() {
                    let _ack = self.delete(&pages).await.is_ok();
                    #[cfg(test)]
                    {
                        self.delete_ack = _ack;
                    }
                }
                return Err(if sent.load(Ordering::Acquire) || tx.is_some() {
                    Unconfirmed
                } else {
                    Revoked
                });
            }
            let (header, bytes) = packet.ok_or(Unconfirmed)??;
            let done = (self.api.page)(&mut pages, t, query, &mut self.seen, header, &bytes)?;
            current(self.api.scope, self.review, cancelling)?;
            if done {
                let (started, rows) = (self.api.finish)(pages)?;
                if query == Query::Begin {
                    self.transaction = Some(started.ok_or(Unconfirmed)?);
                }
                return Ok(Reply { rows, witness });
            }
            #[cfg(test)]
            if query == Query::Attest
                && let Some(notify) = self.pause.take()
            {
                notify.send(()).map_err(|_| Unconfirmed)?;
                timeout_at(self.deadline, self.stop.cancelled())
                    .await
                    .map_err(|_| Unconfirmed)?;
            }
        }
        Err(Unconfirmed)
    }

    async fn read_schema(&mut self) -> Result<Vec<Field>> {
        let review = self.review;
        let t = &review.remote()?.source.target;
        let mut previous = None;
        for query in [Query::Attest, Query::Columns, Query::Columns, Query::Attest] {
            let reply = self.statement(query, false).await?;
            if query == Query::Columns {
                let fields = (self.api.fields)(t, reply.witness, reply.rows)?;
                if previous.as_ref().is_some_and(|old| old != &fields) {
                    return Err(Permissions);
                }
                previous = Some(fields);
            } else {
                (self.api.grants)(query, t, reply.witness, &reply.rows)?;
            }
        }
        previous.ok_or(Failed)
    }

    async fn run(&mut self) -> Result<Projection> {
        self.statement(Query::Begin, false).await?;
        let result = self.read_schema().await;
        if self.stop.is_cancelled() {
            // A revoked session cannot make another login. Only a positively
            // confirmed local cancellation can request rollback of this UUID.
            let _ = self.statement(Query::Rollback, true).await;
            return Err(Unconfirmed);
        }
        if matches!(&result, Err(Unconfirmed | Revoked | Failure::Route)) {
            // Lost continuity. Never reconnect on a new identity, and never
            // report that a lost statement or transaction is closed.
            return Err(Unconfirmed);
        }
        self.statement(Query::Rollback, false)
            .await
            .map_err(|_| Unconfirmed)?;
        // Rollback can finish asynchronously. Require both the clear header and
        // absence in an independent autocommit observation before delivery.
        let released = self
            .statement(Query::Released, false)
            .await
            .map_err(|_| Unconfirmed)?;
        let review = self.review;
        let t = &review.remote()?.source.target;
        (self.api.grants)(Query::Released, t, released.witness, &released.rows)
            .map_err(|_| Unconfirmed)?;
        current(self.api.scope, self.review, false)?;
        (self.api.project)(&self.review.token, t, result?)
    }
}

pub(super) async fn read<P: Default + Send + Sync, S: Default + Send + Sync, H: Send + Sync>(
    api: Adapter<P, S, H>,
    review: &Review,
    stop: &CancellationToken,
) -> Result<Projection> {
    Session::new(api, review, stop).run().await
}

#[cfg(test)]
pub(super) async fn cancel_probe<
    P: Default + Send + Sync,
    S: Default + Send + Sync,
    H: Send + Sync,
>(
    api: Adapter<P, S, H>,
    review: &Review,
    stop: &CancellationToken,
    notify: tokio::sync::oneshot::Sender<()>,
) -> Result<()> {
    let mut client = Session::new(api, review, stop);
    client.pause = Some(notify);
    let result = client.run().await;
    assert!(client.delete_ack);
    result.map(|_| ())
}
