//! Six short, non-pooled HTTPS calls on the approved route. Every call
//! rechecks the operation, live approval and persisted receipt. The query IDs
//! are evidence for this read only, never input to a KILL command.
use super::super::verified_http::{self, Endpoint, unique};
use super::{
    Failure, Observation, Projection, Review, Scope, Target, approved,
    catalog::{self, Query},
};
use Failure::{Failed, Permissions, Revoked, Unconfirmed};
use axum::body::Body;
use hyper::{HeaderMap, Method, Request, StatusCode, Version, header};
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;

fn current(review: &Review) -> Result<()> {
    if review.access.scope != Scope::StarrocksColumns {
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
    op.verify_bound_receipt(&store, false).map_err(|_| Revoked)
}

fn request(t: &Target, query: Query, password: &str) -> Result<Request<Body>> {
    let statement = query.command(t)?;
    let payload = serde_json::json!({
        "query":statement,
        "sessionVariables":{
            "query_timeout":"3",
            "query_mem_limit":"134217728",
            "sql_select_limit":"33",
            "enable_query_cache":"false"
        }
    });
    let auth = verified_http::authorization(t, password)?;
    Request::builder()
        .method(Method::POST)
        .uri(format!(
            "/api/v1/catalogs/default_catalog/databases/{}/sql",
            t.database
        ))
        .header(header::HOST, format!("{}:{}", t.host, t.port))
        .header(header::CONNECTION, "close")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, auth)
        .body(Body::from(payload.to_string()))
        .map_err(|_| Failed)
}

fn response(status: StatusCode, version: Version, headers: &HeaderMap) -> Result<Uuid> {
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(Permissions);
    }
    if status != StatusCode::OK
        || version != Version::HTTP_11
        || !unique(headers, "content-type")
            .is_some_and(|v| v.eq_ignore_ascii_case("application/x-ndjson; charset=utf-8"))
        || unique(headers, "transfer-encoding") != Some("chunked")
        || [
            "location",
            "content-length",
            "content-encoding",
            "content-range",
            "set-cookie",
            "trailer",
            "upgrade",
        ]
        .iter()
        .any(|k| headers.contains_key(*k))
    {
        return Err(Unconfirmed);
    }
    let raw = unique(headers, "x-starrocks-query-id").ok_or(Unconfirmed)?;
    Uuid::parse_str(raw)
        .ok()
        .filter(|u| !u.is_nil() && u.to_string() == raw)
        .ok_or(Unconfirmed)
}

fn reserve(seen: &mut BTreeSet<Uuid>, id: Uuid) -> Result<()> {
    if !seen.insert(id) {
        return Err(Unconfirmed);
    }
    Ok(())
}
fn interrupted(sent: bool, expired: bool) -> Failure {
    if sent {
        Unconfirmed
    } else if expired {
        Failed
    } else {
        Revoked
    }
}
async fn read_one(
    review: &Review,
    stop: &CancellationToken,
    deadline: Instant,
    query: Query,
    seen: &mut BTreeSet<Uuid>,
) -> Result<Zeroizing<Vec<u8>>> {
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    current(review)?;
    let t = &review.remote()?.source.target;
    let pin = approved(t)?;
    let endpoint = Endpoint {
        ca_env: "TAOMNI_ORCH_STARROCKS_CA_PEM",
        root: &pin.root_sha256,
        leaf: &pin.certificate_sha256,
    };
    let sent = AtomicBool::new(false);
    let call = verified_http::exchange(
        review,
        endpoint,
        &sent,
        || current(review),
        |password| request(t, query, password),
        response,
    );
    // FE cancels when it observes disconnect. A local close cannot prove
    // that observation. Never spend a second login on a reused connection ID.
    let (id, bytes) = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(interrupted(sent.load(Ordering::Acquire),false)),
        reply=timeout_at(deadline,call)=>reply.map_err(|_|interrupted(sent.load(Ordering::Acquire),true))??,
    };
    reserve(seen, id)?;
    current(review)?;
    Ok(bytes)
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    let deadline = Instant::now() + Duration::from_secs(18);
    let t = &review.remote()?.source.target;
    let mut seen = BTreeSet::new();
    let mut previous = None;
    for query in [
        Query::Reader,
        Query::Public,
        Query::Columns,
        Query::Columns,
        Query::Public,
        Query::Reader,
    ] {
        let bytes = read_one(&review, &stop, deadline, query, &mut seen).await?;
        if matches!(query, Query::Columns) {
            let rows = catalog::fields(&bytes, t)?;
            if previous.as_ref().is_some_and(|old| old != &rows) {
                return Err(Permissions);
            }
            previous = Some(rows);
        } else {
            catalog::grants(&bytes, t, query)?
        }
    }
    current(&review)?;
    Ok(Projection::StarrocksColumns(Observation::checked(
        &review.token,
        t,
        previous.ok_or(Failed)?,
    )?))
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn cancel_probe(
    review: &Review,
    stop: &CancellationToken,
) -> Result<()> {
    read_one(
        review,
        stop,
        Instant::now() + Duration::from_secs(7),
        Query::Delay,
        &mut BTreeSet::new(),
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
