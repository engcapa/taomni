//! HTTP/1.1 is carried by an already approved TLS stream. There is no URL
//! resolver, redirect policy, pooled connection, retry or ambient proxy.
use super::{
    Failure, Observation, Projection, Review, Scope, Target, approved,
    catalog::{self, Query},
};
use Failure::{Cancelled, Failed, Permissions, Revoked, Unconfirmed};
use axum::body::Body;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hyper::{
    HeaderMap, Method, Request, StatusCode, Version,
    body::{Bytes, Incoming},
    client::conn::http1,
    header::{self, HeaderValue},
};
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;
const MAX_BYTES: usize = 65536;

fn current(review: &Review, stop: bool) -> Result<()> {
    if review.access.scope != Scope::ClickhouseColumns {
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
        op.verify_clickhouse_stop(&store)
    } else {
        op.verify_bound_receipt(&store, false)
    }
    .map_err(|_| Revoked)
}

fn request(t: &Target, query: Query, id: Uuid, password: &str) -> Result<Request<Body>> {
    let sql = query.command(t)?;
    if password.is_empty() || password.len() > 4096 || password.chars().any(char::is_control) {
        return Err(Revoked);
    }
    let pair = Zeroizing::new(format!("{}:{password}", t.principal));
    let mut raw = Zeroizing::new("Basic ".to_owned());
    STANDARD.encode_string(pair.as_bytes(), &mut raw);
    let mut auth = HeaderValue::from_str(&raw).map_err(|_| Revoked)?;
    auth.set_sensitive(true);
    Request::builder()
        .method(Method::POST)
        .uri(format!("/?query_id={id}&wait_end_of_query=1"))
        .header(header::HOST, format!("{}:{}", t.host, t.port))
        .header(header::CONNECTION, "close")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::CONTENT_TYPE, "text/plain; charset=UTF-8")
        .header(header::AUTHORIZATION, auth)
        .header("x-clickhouse-database", &t.database)
        .body(Body::from(sql))
        .map_err(|_| Failed)
}

fn unique<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    let mut values = headers.get_all(key).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first)
}
fn headers(
    status: StatusCode,
    version: Version,
    headers: &HeaderMap,
    id: Uuid,
    query: Query,
) -> Result<()> {
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(Permissions);
    }
    let format = if query.is_stop() {
        "JSONEachRow"
    } else {
        "JSONCompactEachRow"
    };
    let media = unique(headers, "content-type").and_then(|v| v.split(';').next());
    if status != StatusCode::OK
        || version != Version::HTTP_11
        || unique(headers, "x-clickhouse-query-id") != Some(id.to_string().as_str())
        || !matches!(
            media,
            Some("application/json" | "application/x-ndjson" | "text/plain")
        )
        || (headers.contains_key("x-clickhouse-format")
            && unique(headers, "x-clickhouse-format") != Some(format))
        || [
            "location",
            "content-encoding",
            "content-range",
            "set-cookie",
            "trailer",
            "upgrade",
            "x-clickhouse-exception-code",
        ]
        .iter()
        .any(|k| headers.contains_key(*k))
        || (headers.contains_key("transfer-encoding")
            && (headers.contains_key("content-length")
                || unique(headers, "transfer-encoding") != Some("chunked")))
        || (headers.contains_key("content-length")
            && !unique(headers, "content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|n| (1..=MAX_BYTES).contains(&n)))
    {
        return Err(Unconfirmed);
    }
    Ok(())
}

async fn collect<B>(mut body: B) -> Result<Zeroizing<Vec<u8>>>
where
    B: hyper::body::Body<Data = Bytes> + Unpin,
{
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(frame) =
        std::future::poll_fn(|cx| std::pin::Pin::new(&mut body).poll_frame(cx)).await
    {
        let data = frame
            .map_err(|_| Unconfirmed)?
            .into_data()
            .map_err(|_| Unconfirmed)?;
        if data.len() > MAX_BYTES - bytes.len() {
            return Err(Unconfirmed);
        }
        bytes.extend_from_slice(&data);
    }
    if bytes.is_empty() {
        return Err(Unconfirmed);
    }
    Ok(bytes)
}

async fn exchange(
    review: &Review,
    query: Query,
    id: Uuid,
    sent: &AtomicBool,
) -> Result<Zeroizing<Vec<u8>>> {
    current(review, query.is_stop())?;
    let remote = review.remote()?;
    let t = &remote.source.target;
    let pin = approved(t)?;
    let pem = std::env::var("TAOMNI_ORCH_CLICKHOUSE_CA_PEM").map_err(|_| Permissions)?;
    let tls =
        super::super::verified_tls::connector(&pem, &pin.root_sha256, &pin.certificate_sha256)?;
    let socket = remote.route.connect(t).await.map_err(|_| Failure::Route)?;
    current(review, query.is_stop())?;
    let stream = tls
        .connect(&t.host, socket)
        .await
        .map_err(|_| Permissions)?;
    let leaf = stream
        .get_ref()
        .peer_certificate()
        .map_err(|_| Permissions)?
        .ok_or(Permissions)?;
    if hex::encode(Sha256::digest(leaf.to_der().map_err(|_| Permissions)?))
        != pin.certificate_sha256
    {
        return Err(Permissions);
    }
    let (mut sender, connection) = http1::Builder::new()
        .max_headers(32)
        .max_buf_size(16384)
        .handshake::<_, Body>(TokioIo::new(stream))
        .await
        .map_err(|_| Failed)?;
    current(review, query.is_stop())?;
    let request = {
        let _guard = review.gate.lock().map_err(|_| Revoked)?;
        let password = remote.source.credential().map_err(|_| Revoked)?;
        request(t, query, id, &password)?
    };
    let work = async {
        current(review, query.is_stop())?;
        sent.store(true, Ordering::Release);
        let response: hyper::Response<Incoming> = sender
            .send_request(request)
            .await
            .map_err(|_| Unconfirmed)?;
        headers(
            response.status(),
            response.version(),
            response.headers(),
            id,
            query,
        )?;
        collect(response.into_body()).await
    };
    tokio::pin!(work);
    tokio::select! {
        biased;
        r=&mut work=>r,
        finished=connection=>{
            finished.map_err(|_|if sent.load(Ordering::Acquire){Unconfirmed}else{Failed})?;
            work.await
        }
    }
}

async fn cancel(review: &Review, query: Query, id: Uuid) -> Result<()> {
    let response = exchange(
        review,
        Query::Kill(id),
        Uuid::new_v4(),
        &AtomicBool::new(false),
    )
    .await?;
    current(review, true)?;
    catalog::stopped(&response, id, &review.remote()?.source.target, query)
}

async fn read_one(
    review: &Review,
    stop: &CancellationToken,
    deadline: Instant,
    query: Query,
) -> Result<(Uuid, Zeroizing<Vec<u8>>)> {
    if stop.is_cancelled() || query.is_stop() {
        return Err(Revoked);
    }
    let id = Uuid::new_v4();
    let sent = AtomicBool::new(false);
    // End the original connection before the bounded cancellation attempt.
    // Never report a completed stop from a local socket close or timeout.
    let outcome = tokio::select! {
        biased;
        _=stop.cancelled()=>None,
        reply=timeout_at(deadline,exchange(review,query,id,&sent))=>Some(reply),
    };
    match outcome {
        Some(Ok(bytes)) => {
            let bytes = bytes?;
            current(review, false)?;
            Ok((id, bytes))
        }
        Some(Err(_)) => Err(if sent.load(Ordering::Acquire) {
            Unconfirmed
        } else {
            Failed
        }),
        None if !sent.load(Ordering::Acquire) => Err(Revoked),
        None if matches!(
            timeout(Duration::from_secs(4), cancel(review, query, id)).await,
            Ok(Ok(()))
        ) =>
        {
            Err(Cancelled)
        }
        None => Err(Unconfirmed),
    }
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    let deadline = Instant::now() + Duration::from_secs(18);
    let t = &review.remote()?.source.target;
    let mut first = None;
    for _ in 0..2 {
        let (_, grants) = read_one(&review, &stop, deadline, Query::Grants).await?;
        catalog::grants(&grants, t)?;
        let (id, columns) = read_one(&review, &stop, deadline, Query::Columns).await?;
        let rows = catalog::fields(&columns, id, t)?;
        if let Some(previous) = first.take() {
            if rows != previous {
                return Err(Permissions);
            }
            current(&review, false)?;
            return Ok(Projection::ClickhouseColumns(Observation::checked(
                &review.token,
                t,
                rows,
            )?));
        }
        first = Some(rows);
    }
    Err(Failed)
}

// Only the ignored GitHub fixture can opt into this server-side delay.
// Production commands cannot select arbitrary SQL or a query ID.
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
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn r1086_clickhouse_authorization_is_sensitive_and_the_request_never_embeds_a_credential_or_address_in_its_uri()
     {
        let t: Target = serde_json::from_value(super::super::example()).unwrap();
        let id = Uuid::new_v4();
        let password = "synthetic-service-key";
        for kind in [Query::Columns, Query::Grants, Query::Kill(Uuid::new_v4())] {
            let r = request(&t, kind, id, password).unwrap();
            assert_eq!(r.method(), Method::POST);
            assert_eq!(
                r.uri().to_string(),
                format!("/?query_id={id}&wait_end_of_query=1")
            );
            assert_eq!(r.headers()["host"], "catalog.invalid:8443");
            assert_eq!(r.headers()["x-clickhouse-database"], "geometry");
            assert!(r.headers()["authorization"].is_sensitive());
            assert!(!r.headers().contains_key("proxy-authorization"));
            assert!(!format!("{r:?}").contains(&STANDARD.encode(format!("ch_reader:{password}"))));
            let sql = collect(r.into_body()).await.unwrap();
            assert_eq!(sql.as_slice(), kind.command(&t).unwrap().as_bytes());
            assert!(!std::str::from_utf8(&sql).unwrap().contains(password));
        }
        for invalid in ["", "abc\nkey", "abc\rkey", "\0", "abc\tkey"] {
            assert!(request(&t, Query::Columns, id, invalid).is_err());
        }
    }
    #[test]
    fn r1086_clickhouse_no_redirect_foreign_nonce_cookie_compression_or_ambiguous_framing() {
        let id = Uuid::new_v4();
        let mut valid = HeaderMap::new();
        valid.insert(
            "content-type",
            HeaderValue::from_static("application/json; charset=UTF-8"),
        );
        valid.insert("x-clickhouse-query-id", id.to_string().parse().unwrap());
        valid.insert(
            "x-clickhouse-format",
            HeaderValue::from_static("JSONCompactEachRow"),
        );
        valid.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        let check =
            |h: &HeaderMap| headers(StatusCode::OK, Version::HTTP_11, h, id, Query::Columns);
        assert!(check(&valid).is_ok());
        for key in [
            "location",
            "content-encoding",
            "x-clickhouse-query-id",
            "content-type",
            "x-clickhouse-format",
            "content-length",
            "x-clickhouse-exception-code",
            "content-range",
            "set-cookie",
            "trailer",
            "upgrade",
        ] {
            let mut copy = valid.clone();
            copy.append(key, HeaderValue::from_static("1"));
            assert!(check(&copy).is_err(), "{key}");
        }
        for code in [201, 206, 301, 302, 303, 307, 308, 401, 403, 404, 500] {
            assert!(
                headers(
                    StatusCode::from_u16(code).unwrap(),
                    Version::HTTP_11,
                    &valid,
                    id,
                    Query::Columns
                )
                .is_err()
            );
        }
        assert!(
            headers(
                StatusCode::OK,
                Version::HTTP_11,
                &valid,
                Uuid::new_v4(),
                Query::Columns
            )
            .is_err()
        );
        assert!(
            headers(
                StatusCode::OK,
                Version::HTTP_11,
                &valid,
                id,
                Query::Kill(Uuid::new_v4())
            )
            .is_err()
        );
    }
    #[tokio::test]
    async fn r1086_clickhouse_responses_have_an_independent_aggregate_byte_limit() {
        assert!(collect(Body::empty()).await.is_err());
        assert_eq!(
            collect(Body::from(vec![b'x'; MAX_BYTES]))
                .await
                .unwrap()
                .len(),
            MAX_BYTES
        );
        assert!(
            collect(Body::from(vec![b'x'; MAX_BYTES + 1]))
                .await
                .is_err()
        );
    }
}
