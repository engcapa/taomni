//! Each POST/GET is a fresh, pinned connection on the reviewed route.
//! Only the original owner can authorize a DELETE after local cancellation.
use super::super::verified_http::{self, Endpoint};
use super::{
    Failure, Field, Observation, Projection, Review, Scope, Target, approved,
    catalog::{self, Query},
    protocol::{self, Pages, Queries},
};
use Failure::{Failed, Permissions, Revoked, Unconfirmed};
use axum::body::Body;
use hyper::{Method, Request, header};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

fn current(review: &Review, cancelling: bool) -> Result<()> {
    if review.access.scope != Scope::TrinoColumns {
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
        op.verify_trino_stop(&store)
    } else {
        op.verify_bound_receipt(&store, false)
    }
    .map_err(|_| Revoked)
}
fn endpoint(t: &Target) -> Result<Endpoint<'_>> {
    let pin = approved(t)?;
    Ok(Endpoint {
        ca_env: "TAOMNI_ORCH_TRINO_CA_PEM",
        root: &pin.root_sha256,
        leaf: &pin.certificate_sha256,
    })
}

enum Step<'a> {
    Start(Query, Option<Uuid>, Uuid),
    Next(&'a Pages),
    Delete(&'a Pages),
}

fn request(t: &Target, step: Step<'_>, password: &str) -> Result<Request<Body>> {
    approved(t)?;
    let builder = Request::builder()
        .header(header::HOST, format!("{}:{}", t.host, t.port))
        .header(
            header::AUTHORIZATION,
            verified_http::authorization(t, password)?,
        )
        .header(header::CONNECTION, "close")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::ACCEPT, "application/json")
        .header("x-trino-user", &t.principal);
    match step {
        Step::Start(query, transaction, witness) => {
            let sql = query.command(t, transaction, witness)?;
            let id = match query {
                Query::Begin | Query::Released => "NONE".to_owned(),
                _ => transaction.ok_or(Failed)?.to_string(),
            };
            builder
                .method(Method::POST)
                .uri("/v1/statement")
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header("x-trino-source", "taomni-catalog")
                .header("x-trino-catalog", &t.database)
                .header("x-trino-schema", &t.schema)
                .header(
                    "x-trino-session",
                    "query_max_run_time=6s,query_max_execution_time=5s",
                )
                .header("x-trino-transaction-id", id)
                .body(Body::from(sql))
        }
        Step::Next(pages) | Step::Delete(pages) => {
            let path = pages.path().ok_or(Failed)?;
            let method = if matches!(step, Step::Delete(_)) {
                Method::DELETE
            } else {
                Method::GET
            };
            builder.method(method).uri(path).body(Body::empty())
        }
    }
    .map_err(|_| Failed)
}

struct Session<'a> {
    review: &'a Review,
    stop: &'a CancellationToken,
    deadline: Instant,
    seen: Queries,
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
impl<'a> Session<'a> {
    fn new(review: &'a Review, stop: &'a CancellationToken) -> Self {
        Self {
            review,
            stop,
            deadline: Instant::now() + Duration::from_secs(16),
            seen: Queries::default(),
            transaction: None,
            #[cfg(test)]
            pause: None,
            #[cfg(test)]
            delete_ack: false,
        }
    }

    // This exact, already authenticated cursor is the only possible DELETE
    // target. A 204 result is receipt, never proof of a stopped query.
    async fn delete(&self, pages: &Pages) -> Result<()> {
        if !self.stop.is_cancelled() || pages.path().is_none() {
            return Err(Revoked);
        }
        current(self.review, true)?;
        let review = self.review;
        let t = &review.remote()?.source.target;
        let sent = AtomicBool::new(false);
        let call = verified_http::cancel(
            self.review,
            endpoint(t)?,
            &sent,
            || current(self.review, true),
            |password| request(t, Step::Delete(pages), password),
            |status, version, h| protocol::headers(status, version, h, true).map(|_| ()),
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
        let mut pages = Pages::default();
        let sent = AtomicBool::new(false);
        let tx = self.transaction;
        for _ in 0..protocol::MAX_PAGES {
            if Instant::now() >= self.deadline {
                return Err(Unconfirmed);
            }
            let call = verified_http::exchange(
                self.review,
                endpoint(t)?,
                &sent,
                || current(self.review, cancelling),
                |password| {
                    let step = if pages.path().is_some() {
                        Step::Next(&pages)
                    } else {
                        Step::Start(query, tx, witness)
                    };
                    request(t, step, password)
                },
                |status, version, h| protocol::headers(status, version, h, false),
            );
            let packet = tokio::select! {
                biased;
                _=self.stop.cancelled(),if !cancelling=>None,
                reply=timeout_at(self.deadline,call)=>Some(reply.map_err(|_|Unconfirmed)?),
            };
            if !cancelling && (packet.is_none() || self.stop.is_cancelled()) {
                if pages.path().is_some() {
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
            let done = pages.push(t, query, &mut self.seen, header, &bytes)?;
            current(self.review, cancelling)?;
            if done {
                let (started, rows) = pages.finish()?;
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
                let fields = catalog::fields(t, reply.witness, reply.rows)?;
                if previous.as_ref().is_some_and(|old| old != &fields) {
                    return Err(Permissions);
                }
                previous = Some(fields);
            } else {
                catalog::grants(query, t, reply.witness, &reply.rows)?;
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
        // 484 aborts asynchronously. Require both the clear header and
        // absence in an independent autocommit observation before delivery.
        let released = self
            .statement(Query::Released, false)
            .await
            .map_err(|_| Unconfirmed)?;
        let review = self.review;
        let t = &review.remote()?.source.target;
        catalog::grants(Query::Released, t, released.witness, &released.rows)
            .map_err(|_| Unconfirmed)?;
        current(self.review, false)?;
        Ok(Projection::TrinoColumns(Observation::checked(
            &self.review.token,
            t,
            result?,
        )?))
    }
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    Session::new(&review, &stop).run().await
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn cancel_probe(
    review: &Review,
    stop: &CancellationToken,
    notify: tokio::sync::oneshot::Sender<()>,
) -> Result<()> {
    let mut client = Session::new(review, stop);
    client.pause = Some(notify);
    let result = client.run().await;
    assert!(client.delete_ack);
    result.map(|_| ())
}
#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
