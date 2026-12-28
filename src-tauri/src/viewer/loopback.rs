//! Ephemeral loopback HTTP listener shared by macOS local HTML previews,
//! byte-range media streams and the bundled draw.io renderer on Windows/macOS.
//!
//! WKWebView refuses to commit opaque `sandbox` iframes from custom URL
//! schemes or unrouted `*.localhost` hostnames. Serving preview tokens over
//! loopback HTTP preserves `GET`-only capability isolation and sandbox CSP.
//! HTML preview routes live in `viewer::local_html` and plug in through
//! [`register_preview_handler`]; this module never depends on the browser.

use axum::Router;
use axum::body::Body;
use axum::http::header::{HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, Request, Response, StatusCode, header};
use axum::routing::any;
use std::future::Future;
use std::net::TcpListener;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use tokio::runtime::Builder;

/// A preview route registered by the local browser module. It receives a
/// `GET`-only capability request whose URI carries the loopback authority.
pub(crate) type PreviewFallback = Arc<
    dyn Fn(
            tauri::http::Request<Vec<u8>>,
            String,
        ) -> Pin<Box<dyn Future<Output = tauri::http::Response<Vec<u8>>> + Send>>
        + Send
        + Sync,
>;

struct LoopbackServer {
    port: u16,
    origin: String,
    host_header: String,
}

static SERVER: OnceLock<LoopbackServer> = OnceLock::new();
static PREVIEW_FALLBACK: OnceLock<PreviewFallback> = OnceLock::new();

fn server() -> &'static LoopbackServer {
    SERVER.get_or_init(start_server)
}

/// Register the local preview fallback exactly once. Returns `false` when a
/// handler was already installed (idempotent for repeated startup/tests).
pub(crate) fn register_preview_handler(handler: PreviewFallback) -> bool {
    PREVIEW_FALLBACK.set(handler).is_ok()
}

fn start_server() -> LoopbackServer {
    let listener = TcpListener::bind("127.0.0.1:0")
        .expect("viewer preview loopback listener must bind to 127.0.0.1:0");
    listener
        .set_nonblocking(true)
        .expect("viewer preview loopback listener must be nonblocking");
    let port = listener
        .local_addr()
        .expect("viewer preview loopback listener must have a local address")
        .port();
    let origin = format!("http://127.0.0.1:{port}");
    let host_header = format!("127.0.0.1:{port}");
    std::thread::Builder::new()
        .name("viewer-preview-loopback".into())
        .spawn(move || {
            let runtime = Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .thread_name("viewer-preview-http")
                .build()
                .expect("viewer preview loopback runtime must initialize");
            runtime.block_on(async move {
                let tcp = tokio::net::TcpListener::from_std(listener)
                    .expect("viewer preview tokio listener conversion must succeed");
                let app = Router::new().fallback(any(handle_request));
                if let Err(error) = axum::serve(tcp, app).await {
                    log::error!("viewer preview loopback server failed: {error}");
                }
            });
        })
        .expect("viewer preview loopback thread must spawn");
    LoopbackServer {
        port,
        origin,
        host_header,
    }
}

pub(crate) fn origin() -> &'static str {
    &server().origin
}

/// Test-only listener accessors; production routing uses `server()` directly.
#[cfg(test)]
pub(crate) fn port() -> u16 {
    server().port
}

#[cfg(test)]
pub(crate) fn host_header() -> &'static str {
    &server().host_header
}

pub(crate) fn is_origin_authority(scheme: &str, authority: &str) -> bool {
    SERVER
        .get()
        .is_some_and(|srv| scheme == "http" && authority == srv.host_header)
}

pub(crate) fn is_own_url(url: &url::Url) -> bool {
    SERVER.get().is_some_and(|srv| {
        url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port() == Some(srv.port)
    })
}

fn plain_error(status: StatusCode, message: &str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Content-Security-Policy", "default-src 'none'; sandbox")
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "null")
        .body(Body::from(message.as_bytes().to_vec()))
        .unwrap()
}

fn convert_response(resp: tauri::http::Response<Vec<u8>>) -> Response<Body> {
    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut builder = Response::builder().status(status);
    if let Some(headers) = builder.headers_mut() {
        for (name, value) in resp.headers() {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_str().as_bytes()),
                HeaderValue::from_bytes(value.as_bytes()),
            ) {
                headers.append(name, value);
            }
        }
    }
    builder
        .body(Body::from(resp.into_body()))
        .unwrap_or_else(|_| plain_error(StatusCode::BAD_GATEWAY, "permission: Invalid response"))
}

fn valid_host(headers: &HeaderMap, expected: &str) -> bool {
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| host == expected)
}

async fn handle_request(req: Request<Body>) -> Response<Body> {
    let srv = server();
    if !valid_host(req.headers(), &srv.host_header) {
        return plain_error(StatusCode::FORBIDDEN, "permission: Invalid preview host");
    }
    if let Some(token) = req.uri().path().strip_prefix("/media/")
        && (req.method() == Method::GET || req.method() == Method::HEAD)
    {
        return super::media_stream::serve(&req, token);
    }
    if req.method() != Method::GET {
        return plain_error(StatusCode::METHOD_NOT_ALLOWED, "permission: GET only");
    }
    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    if let Some(response) = super::drawio_frame::serve(&srv.origin, req.uri().path()) {
        return response;
    }
    let Some(fallback) = PREVIEW_FALLBACK.get().cloned() else {
        return plain_error(StatusCode::FORBIDDEN, "permission: Expired preview token");
    };
    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or("/");
    let uri = format!("{}{}", srv.origin, path_and_query);
    let Ok(tauri_req) = tauri::http::Request::builder()
        .method(tauri::http::Method::GET)
        .uri(uri)
        .body(Vec::new())
    else {
        return plain_error(StatusCode::FORBIDDEN, "permission: Invalid preview URI");
    };
    convert_response(fallback(tauri_req, srv.origin.clone()).await)
}

#[cfg(test)]
mod tests {
    use super::{is_origin_authority, is_own_url, origin, port, server};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    fn http_request(port: u16, raw: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn drawio_renderer_serves_only_assets_under_its_own_capability() {
        let entry = url::Url::parse(&crate::viewer::drawio_frame::url()).unwrap();
        let srv = server();
        let get = |path: &str| {
            http_request(
                srv.port,
                &format!(
                    "GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
                    srv.host_header
                ),
            )
        };
        let response = get(entry.path());
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("sandbox allow-scripts; script-src http://127.0.0.1:"));
        assert!(response.contains("img-src data:; font-src data:"));
        assert!(response.contains("data-engine="));
        let bridge = get(entry.join("bridge.js").unwrap().path());
        assert!(bridge.starts_with("HTTP/1.1 200 OK"));
        assert!(bridge.contains("drawio-ready"));
        let engine = get(entry.join("viewer.js").unwrap().path());
        assert!(engine.starts_with("HTTP/1.1 200 OK"));
        assert!(engine.len() > 4_000_000);
        let unknown = get(entry.join("unknown.js").unwrap().path());
        assert!(unknown.starts_with("HTTP/1.1 404"));
        let unowned = get("/_drawio-renderer/00000000000000000000000000000000/viewer.js");
        assert!(unowned.starts_with("HTTP/1.1 404"));
        assert!(!unowned.contains(entry.path().split('/').nth(2).unwrap()));
    }

    #[test]
    fn loopback_authenticates_host_and_origin_for_shared_routes() {
        let srv = server();
        let origin_url = origin();
        assert!(is_origin_authority("http", &srv.host_header));
        assert!(!is_origin_authority("https", &srv.host_header));
        assert!(!is_origin_authority("http", "127.0.0.1:1"));
        assert_eq!(port(), srv.port);

        let parsed_own = url::Url::parse(&format!("{origin_url}/abc")).unwrap();
        assert!(is_own_url(&parsed_own));
        // The listener rejects spoofed Host headers before any route runs.
        let bad_host = http_request(
            srv.port,
            "GET /media/00000000-0000-0000-0000-000000000000 HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
        );
        assert!(bad_host.starts_with("HTTP/1.1 403"), "{bad_host}");
        let bad_method = http_request(
            srv.port,
            &format!(
                "POST /anything HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                srv.host_header
            ),
        );
        assert!(bad_method.starts_with("HTTP/1.1 405"), "{bad_method}");
    }
}
