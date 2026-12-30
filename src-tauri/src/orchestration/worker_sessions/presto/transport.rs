//! The original Presto coordinator is the sole request authority.
use super::super::{
    hive_transaction::{self, Adapter},
    verified_http::{self, Endpoint},
};
use super::{
    Failure, Observation, Projection, Review, Scope, Target, approved,
    catalog::{self, Query, Statements},
    protocol::{self, Pages, Queries},
};
use Failure::Failed;
use axum::body::Body;
use hyper::{Method, Request, header};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;
type Step<'a> = hive_transaction::Step<'a, Pages>;
fn endpoint(t: &Target) -> Result<Endpoint<'_>> {
    let pin = approved(t)?;
    Ok(Endpoint {
        ca_env: "TAOMNI_ORCH_PRESTO_CA_PEM",
        root: &pin.root_sha256,
        leaf: &pin.certificate_sha256,
    })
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
        .header("x-presto-user", &t.principal);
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
                .header("x-presto-source", "taomni-catalog")
                .header("x-presto-catalog", &t.database)
                .header("x-presto-schema", &t.schema)
                .header(
                    "x-presto-session",
                    "query_max_run_time=6s,query_max_execution_time=5s",
                )
                .header("x-presto-transaction-id", id)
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

fn adapter() -> Adapter<Pages, Queries, protocol::Header> {
    Adapter {
        scope: Scope::PrestoColumns,
        max_pages: protocol::MAX_PAGES,
        endpoint,
        request,
        headers: protocol::headers,
        path: Pages::path,
        page: Pages::push,
        finish: Pages::finish,
        fields: catalog::fields,
        grants: catalog::grants,
        project: |ticket, t, rows| {
            Observation::checked(ticket, t, rows).map(Projection::PrestoColumns)
        },
    }
}
pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    hive_transaction::read(adapter(), &review, &stop).await
}
#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn cancel_probe(
    review: &Review,
    stop: &CancellationToken,
    notify: tokio::sync::oneshot::Sender<()>,
) -> Result<()> {
    hive_transaction::cancel_probe(adapter(), review, stop, notify).await
}
#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
