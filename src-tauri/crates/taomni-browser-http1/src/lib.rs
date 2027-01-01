//! Forward one explicitly authorized HTTP request, not an unstructured stream.
//! Hyper owns request/response framing in both directions, including normal
//! uploads, informational responses and chunked bodies. A real WebSocket 101
//! is the only ordinary HTTP exchange that can become a bidirectional tunnel.
mod head;
mod io;
use bytes::Bytes;
pub use head::{IncomingHead, read_admission, read_admission_with_upgrade};
use http_body_util::{BodyExt, Empty, combinators::UnsyncBoxBody};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Uri, Version,
    body::Incoming,
    header::{self, HeaderName, HeaderValue},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use std::{
    io as stdio,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncRead, AsyncWrite};

/// Caller has authenticated and checked these values against the same route.
/// Never derive Debug or emit the per-upstream credential in an error.
pub struct Admitted {
    pub method: String,
    pub submitted_target: String,
    pub canonical_destination: String,
    pub canonical_authority: String,
    pub upstream_proxy_auth: Option<String>,
}
type Body = UnsyncBoxBody<Bytes, hyper::Error>;
fn empty(status: StatusCode) -> Response<Body> {
    let body = Empty::<Bytes>::new()
        .map_err(|never| match never {})
        .boxed_unsync();
    let mut r = Response::new(body);
    *r.status_mut() = status;
    r.headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    r
}
fn tokens<'a>(h: &'a HeaderMap, name: HeaderName) -> impl Iterator<Item = &'a str> {
    h.get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(',').map(str::trim))
}
fn websocket(h: &HeaderMap) -> bool {
    let mut u = tokens(h, header::UPGRADE);
    u.next()
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
        && u.next().is_none()
        && tokens(h, header::CONNECTION).any(|v| v.eq_ignore_ascii_case("upgrade"))
}
fn clean(h: &mut HeaderMap) {
    let list: Vec<HeaderName> = tokens(h, header::CONNECTION)
        .filter_map(|s| HeaderName::from_bytes(s.as_bytes()).ok())
        .collect();
    for name in list {
        h.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-connection",
        "proxy-authorization",
        "proxy-authenticate",
        "upgrade",
        "transfer-encoding",
        "te",
        "trailer",
    ] {
        h.remove(name);
    }
}
fn clean_trailers(headers: &mut HeaderMap) {
    clean(headers);
    // Hop authentication, routing, framing and credentials belong to the
    // admitted head, never to metadata delivered at the end of a body.
    for name in [
        "host",
        "content-length",
        "authorization",
        "www-authenticate",
        "cookie",
        "set-cookie",
    ] {
        headers.remove(name);
    }
}
fn body(incoming: Incoming) -> Body {
    incoming
        .map_frame(|mut frame| {
            if let Some(h) = frame.trailers_mut() {
                clean_trailers(h);
            }
            frame
        })
        .boxed_unsync()
}
fn mode(h: &mut HeaderMap, upgrade: bool) {
    h.insert(
        header::CONNECTION,
        HeaderValue::from_static(if upgrade { "upgrade" } else { "close" }),
    );
    if upgrade {
        h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    }
}
struct State {
    admitted: Admitted,
    sender: hyper::client::conn::http1::SendRequest<Body>,
    upgraded: tokio::sync::oneshot::Sender<(hyper::upgrade::OnUpgrade, hyper::upgrade::OnUpgrade)>,
}
/// A host-generated proxy failure must not masquerade as a site document.
/// Only real upstream HTTP responses can be committed as that site's content.
fn route_failure() -> stdio::Error {
    stdio::Error::new(stdio::ErrorKind::ConnectionAborted, "browser-proxy-route")
}
async fn forward(
    state: Option<State>,
    mut request: Request<Incoming>,
) -> stdio::Result<Response<Body>> {
    let Some(State {
        admitted,
        mut sender,
        upgraded,
    }) = state
    else {
        return Ok(empty(StatusCode::BAD_REQUEST));
    };
    if request.method().as_str() != admitted.method
        || request.uri().to_string() != admitted.submitted_target
    {
        return Ok(empty(StatusCode::BAD_REQUEST));
    }
    let candidate = request.headers().contains_key(header::UPGRADE);
    let ws = candidate
        && request.method() == Method::GET
        && websocket(request.headers())
        && request
            .headers()
            .get("sec-websocket-version")
            .is_some_and(|v| v == "13")
        && request.headers().contains_key("sec-websocket-key");
    if candidate && !ws {
        return Ok(empty(StatusCode::BAD_REQUEST));
    }
    let expected_accept = ws
        .then(|| {
            request
                .headers()
                .get("sec-websocket-key")
                .map(|k| tungstenite::handshake::derive_accept_key(k.as_bytes()))
        })
        .flatten();
    let upgrade = ws.then(|| hyper::upgrade::on(&mut request));
    let (Ok(dst), Ok(host)) = (
        admitted.canonical_destination.parse::<Uri>(),
        HeaderValue::from_str(&admitted.canonical_authority),
    ) else {
        return Ok(empty(StatusCode::BAD_REQUEST));
    };
    *request.uri_mut() = dst;
    *request.version_mut() = Version::HTTP_11;
    clean(request.headers_mut());
    mode(request.headers_mut(), ws);
    request.headers_mut().insert(header::HOST, host);
    if let Some(raw) = admitted.upstream_proxy_auth {
        let Ok(mut auth) = HeaderValue::from_str(&raw) else {
            return Err(route_failure());
        };
        auth.set_sensitive(true);
        request
            .headers_mut()
            .insert(header::PROXY_AUTHORIZATION, auth);
    }
    let Ok(mut r) = sender.send_request(request.map(body)).await else {
        return Err(route_failure());
    };
    if r.status() == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        return Err(route_failure());
    }
    let switching = r.status() == StatusCode::SWITCHING_PROTOCOLS;
    if switching {
        let Some(client) = upgrade.filter(|_| {
            websocket(r.headers())
                && expected_accept.as_deref().is_some_and(|key| {
                    r.headers()
                        .get("sec-websocket-accept")
                        .is_some_and(|v| v.as_bytes() == key.as_bytes())
                })
        }) else {
            return Err(route_failure());
        };
        if upgraded.send((client, hyper::upgrade::on(&mut r))).is_err() {
            return Err(route_failure());
        }
    }
    clean(r.headers_mut());
    mode(r.headers_mut(), switching);
    Ok(r.map(body))
}

/// The native transport is concrete: keep Hyper's large generic service
/// instantiation in this small library, not in every host's test/application
/// binary. Dropping the boxed operation still cancels the same owned sockets.
pub fn exchange_tcp(
    client: tokio::net::TcpStream,
    upstream: tokio::net::TcpStream,
    prefix: Vec<u8>,
    admitted: Admitted,
    touch: Arc<dyn Fn() + Send + Sync>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = stdio::Result<()>> + Send>> {
    Box::pin(exchange(client, upstream, prefix, admitted, touch))
}

/// The caller retains the lifetime, idle and cancellation budgets across the
/// entire operation, including any upgraded stream. Dropping this future
/// closes both ends and aborts its one owned upstream HTTP driver.
async fn exchange<C, U>(
    client: C,
    upstream: U,
    prefix: Vec<u8>,
    admitted: Admitted,
    touch: Arc<dyn Fn() + Send + Sync>,
) -> stdio::Result<()>
where
    C: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    U: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let upstream = io::Replayed {
        io: upstream,
        prefix: Bytes::new(),
        touch: touch.clone(),
    };
    let (sender, driver) = hyper::client::conn::http1::Builder::new()
        .title_case_headers(true)
        .max_buf_size(64 * 1024)
        .handshake(TokioIo::new(upstream))
        .await
        .map_err(|_| stdio::Error::other("proxy-http-open"))?;
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(driver.with_upgrades());
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    let slot = Mutex::new(Some(State {
        admitted,
        sender,
        upgraded: tx,
    }));
    let service = service_fn(move |req| {
        let state = slot.lock().ok().and_then(|mut v| v.take());
        async move { forward(state, req).await }
    });
    let io = io::Replayed {
        io: client,
        prefix: prefix.into(),
        touch,
    };
    hyper::server::conn::http1::Builder::new()
        .keep_alive(false)
        .max_buf_size(64 * 1024)
        .auto_date_header(false)
        .serve_connection(TokioIo::new(io), service)
        .with_upgrades()
        .await
        .map_err(|_| stdio::Error::other("proxy-http-message"))?;
    if let Ok((a, b)) = rx.try_recv() {
        let (a, b) =
            tokio::try_join!(a, b).map_err(|_| stdio::Error::other("proxy-http-upgrade"))?;
        tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await?;
    }
    Ok(())
}
#[cfg(test)]
mod tests;
