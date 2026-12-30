//! One HTTP/1.1 request on the caller's exact route. The reader supplies
//! product-specific request construction, response checks and live authority.
//! Dropping this future also drops the socket and any unsent request.
use super::{Failure, Review, catalog::Target};
use Failure::{Failed, Permissions, Revoked, Unconfirmed};
use axum::body::Body;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hyper::{
    HeaderMap, Request, StatusCode, Version,
    body::{Bytes, Incoming},
    client::conn::http1,
    header::HeaderValue,
};
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;
pub(super) const MAX_BYTES: usize = 65536;

pub(super) fn authorization(t: &Target, password: &str) -> Result<HeaderValue> {
    if password.is_empty() || password.len() > 4096 || password.chars().any(char::is_control) {
        return Err(Revoked);
    }
    let pair = Zeroizing::new(format!("{}:{password}", t.principal));
    let mut raw = Zeroizing::new("Basic ".to_owned());
    STANDARD.encode_string(pair.as_bytes(), &mut raw);
    let mut auth = HeaderValue::from_str(&raw).map_err(|_| Revoked)?;
    auth.set_sensitive(true);
    Ok(auth)
}
pub(super) fn unique<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    let mut values = headers.get_all(key).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first)
}

pub(super) async fn collect<B>(mut body: B) -> Result<Zeroizing<Vec<u8>>>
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

pub(super) struct Endpoint<'a> {
    pub ca_env: &'static str,
    pub root: &'a str,
    pub leaf: &'a str,
}
pub(super) async fn exchange<R>(
    review: &Review,
    endpoint: Endpoint<'_>,
    sent: &AtomicBool,
    current: impl Fn() -> Result<()>,
    request: impl FnOnce(&str) -> Result<Request<Body>>,
    headers: impl FnOnce(StatusCode, Version, &HeaderMap) -> Result<R>,
) -> Result<(R, Zeroizing<Vec<u8>>)> {
    exchange_impl(review, endpoint, sent, current, request, headers, false).await
}

// A coordinator cancellation can only acknowledge receipt with 204 and no body.
// This never permits a bodyless response on the ordinary metadata path.
pub(super) async fn cancel(
    review: &Review,
    endpoint: Endpoint<'_>,
    sent: &AtomicBool,
    current: impl Fn() -> Result<()>,
    request: impl FnOnce(&str) -> Result<Request<Body>>,
    headers: impl FnOnce(StatusCode, Version, &HeaderMap) -> Result<()>,
) -> Result<()> {
    exchange_impl(review, endpoint, sent, current, request, headers, true)
        .await
        .map(|_| ())
}

async fn exchange_impl<R>(
    review: &Review,
    endpoint: Endpoint<'_>,
    sent: &AtomicBool,
    current: impl Fn() -> Result<()>,
    request: impl FnOnce(&str) -> Result<Request<Body>>,
    headers: impl FnOnce(StatusCode, Version, &HeaderMap) -> Result<R>,
    acknowledgement: bool,
) -> Result<(R, Zeroizing<Vec<u8>>)> {
    current()?;
    let remote = review.remote()?;
    let t = &remote.source.target;
    let pem = std::env::var(endpoint.ca_env).map_err(|_| Permissions)?;
    let tls = super::verified_tls::connector(&pem, endpoint.root, endpoint.leaf)?;
    let socket = remote.route.connect(t).await.map_err(|_| Failure::Route)?;
    current()?;
    let stream = tls
        .connect(&t.host, socket)
        .await
        .map_err(|_| Permissions)?;
    let leaf = stream
        .get_ref()
        .peer_certificate()
        .map_err(|_| Permissions)?
        .ok_or(Permissions)?;
    if hex::encode(Sha256::digest(leaf.to_der().map_err(|_| Permissions)?)) != endpoint.leaf {
        return Err(Permissions);
    }
    let (mut sender, connection) = http1::Builder::new()
        .max_headers(32)
        .max_buf_size(16384)
        .handshake::<_, Body>(TokioIo::new(stream))
        .await
        .map_err(|_| Failed)?;
    current()?;
    let request = {
        let _guard = review.gate.lock().map_err(|_| Revoked)?;
        let password = remote.source.credential().map_err(|_| Revoked)?;
        request(&password)?
    };
    let work = async {
        current()?;
        sent.store(true, Ordering::Release);
        let response: hyper::Response<Incoming> = sender
            .send_request(request)
            .await
            .map_err(|_| Unconfirmed)?;

        let details = headers(response.status(), response.version(), response.headers())?;
        if acknowledgement {
            if response.status() != StatusCode::NO_CONTENT
                || !hyper::body::Body::is_end_stream(response.body())
            {
                return Err(Unconfirmed);
            }
            return Ok((details, Zeroizing::new(Vec::new())));
        }
        Ok((details, collect(response.into_body()).await?))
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
