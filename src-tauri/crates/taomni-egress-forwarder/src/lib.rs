//! Loopback-only local proxy forwarder for explicit browser egress routes.
//!
//! WebKitGTK can only be pointed at a single HTTP proxy URI
//! (`NetworkProxyMode::Custom`), and it does not use credentials embedded in
//! that URI (verified against WebKitGTK 2.52). To support HTTP proxies with
//! Basic auth, SOCKS5 proxies with username/password auth, and per-request
//! upstream switching without leaking traffic directly, the driver starts a
//! short-lived forwarder bound to `127.0.0.1:0` and configures WebKit as
//! `Custom(Some("http://127.0.0.1:<port>"), ignore_hosts=[])`.
//!
//! Design properties (design §6.2):
//! - Loopback only (`127.0.0.1`), current user only: every request must carry
//!   a per-forwarder random token in `Proxy-Authorization: Basic ...`. The
//!   WebKit view answers the forwarder's 407 challenge through the
//!   `authenticate` signal with the in-memory token, so other local processes
//!   cannot use the listener as an open proxy. The token never appears in a
//!   URL, log or error message.
//! - No TLS interception: HTTPS and `wss://` are tunnelled byte-for-byte after
//!   CONNECT; plain HTTP is forwarded either as an absolute-URI request to an
//!   HTTP upstream proxy or through a SOCKS5 tunnel.
//! - Upstream HTTP proxies receive `Proxy-Authorization: Basic` when
//!   credentials are configured; SOCKS5 upstreams use RFC 1929
//!   username/password auth and send target hostnames as domains (DNS is
//!   resolved by the proxy, not locally).
//! - Reserved/application-internal targets are refused before any upstream
//!   connection is attempted (defense in depth for subresource requests that
//!   never reach navigation policy).
//! - The listener and all tunnels are destroyed on drop / route switch; a new
//!   route starts a new forwarder before WebKit is switched and stops the old
//!   one afterwards, so stale tunnels cannot keep the previous egress alive.
//!
//! The module logs nothing about targets, URLs or credentials.

//!
//! Module layout: this file owns the public surface and listener lifecycle;
//! `forward` implements the client-facing HTTP proxy protocol and relay;
//! `upstream` implements upstream HTTP CONNECT and SOCKS5 handshakes; `tests`
//! covers the forwarder with local mock upstreams.

mod diagnostic;
mod forward;
mod limits;
#[cfg(test)]
mod loopback_http_tests;
mod origin;
mod public_connect;
mod upstream;

use forward::*;

mod reserved;
use base64::Engine;
pub use reserved::is_reserved_address;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;

const MAX_HEAD_BYTES: usize = 64 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEAD_TIMEOUT: Duration = Duration::from_secs(20);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CLIENT_GRACE: Duration = Duration::from_secs(30);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// A fixed error identifier; neither endpoint nor credentials appear in diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForwardError {
    detail_id: &'static str,
}

impl ForwardError {
    pub fn detail_id(&self) -> &'static str {
        self.detail_id
    }
}

impl std::fmt::Display for ForwardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.detail_id)
    }
}

impl std::error::Error for ForwardError {}

fn proxy_failed(detail_id: &'static str) -> ForwardError {
    ForwardError { detail_id }
}

/// An explicitly resolved route. Borrow credentials for validation, then keep
/// only the zeroizing instance-owned upstream configuration. No Core state,
/// identity identifiers, or fallback routes are accepted by the forwarder.
pub enum Route<'a> {
    Direct,
    Proxy {
        kind: &'a str,
        host: &'a str,
        port: u16,
        username: &'a str,
        password: &'a str,
    },
}

/// In-memory credentials WebKit presents to the forwarder. Random per route.
#[derive(Clone, zeroize::ZeroizeOnDrop)]
pub struct ProxyToken {
    /// Public challenge nonce, independent from both random credentials.
    pub realm: String,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for ProxyToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProxyToken([redacted])")
    }
}

impl ProxyToken {
    pub fn generate() -> Self {
        Self {
            realm: format!(
                "{}{}",
                taomni_browser_routing::proxy_challenge::RELAY_REALM_PREFIX,
                uuid::Uuid::new_v4().simple()
            ),
            username: uuid::Uuid::new_v4().simple().to_string(),
            password: uuid::Uuid::new_v4().simple().to_string(),
        }
    }

    fn matches_basic(&self, header_value: &str) -> bool {
        let Some((scheme, encoded)) = header_value.trim().split_once(' ') else {
            return false;
        };
        if !scheme.eq_ignore_ascii_case("basic") {
            return false;
        }
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) else {
            return false;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return false;
        };
        text == format!("{}:{}", self.username, self.password)
    }
}

/// Upstream proxy kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamKind {
    Http,
    Socks5,
}

/// Resolved upstream proxy endpoint (credentials stay in memory only).
#[derive(Clone, PartialEq, Eq, zeroize::ZeroizeOnDrop)]
pub struct UpstreamProxy {
    #[zeroize(skip)]
    pub kind: UpstreamKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for UpstreamProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UpstreamProxy([redacted])")
    }
}

impl UpstreamProxy {
    /// Build an upstream description from a resolved egress route. Returns
    /// `Ok(None)` for an explicit direct route. Invalid endpoints fail with
    /// a stable forwarder error and never fall back to direct.
    pub fn from_route(route: &Route<'_>) -> Result<Option<Self>, ForwardError> {
        let Route::Proxy {
            kind,
            host,
            port,
            username,
            password,
        } = route
        else {
            return Ok(None);
        };
        use taomni_browser_routing::proxy_endpoint::{Endpoint, ProxyKind};
        let endpoint = Endpoint::parse(kind, host, *port).map_err(proxy_failed)?;
        endpoint
            .authenticated(username, password)
            .map_err(proxy_failed)?;
        Ok(Some(Self {
            kind: match endpoint.kind {
                ProxyKind::Http => UpstreamKind::Http,
                ProxyKind::Socks5 => UpstreamKind::Socks5,
            },
            host: endpoint.host,
            port: endpoint.port,
            username: (*username).to_owned(),
            password: (*password).to_owned(),
        }))
    }

    fn has_credentials(&self) -> bool {
        !self.username.is_empty() || !self.password.is_empty()
    }
}

fn basic_header(username: &str, password: &str) -> String {
    let token = base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
    format!("Basic {token}")
}

/// Running loopback forwarder. Dropping it stops the listener and closes every
/// tunnel.
pub struct LocalProxyForwarder {
    restriction: Option<Arc<origin::HttpOrigin>>,
    addr: SocketAddr,
    token: ProxyToken,
    shutdown: Option<watch::Sender<bool>>,
    thread: Option<std::thread::JoinHandle<()>>,
    done: Option<std::sync::mpsc::Receiver<()>>,
}

// Direct connections resolve and pin a vetted address in the host.
// No upstream error can be converted into a direct connection.
enum Peer {
    Proxy(UpstreamProxy),
    WebProxy(UpstreamProxy, WebPolicy),
    WebDirect(WebPolicy),
    LoopbackHttp(std::net::SocketAddrV4),
    LoopbackTls(std::net::SocketAddrV4),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WebPolicy {
    PublicProbe,
    Browser,
}

impl WebPolicy {
    fn accepts(self, host: &str, port: u16) -> bool {
        use taomni_browser_routing::{browser_web, public_web};
        match self {
            Self::PublicProbe => public_web::endpoint(host, port),
            Self::Browser => browser_web::endpoint(host, port),
        }
    }
}

const LOOPBACK_DOCUMENT: &str = "document.taomni.test";

impl LocalProxyForwarder {
    /// Keep CEF behind the authenticated listener even on an explicit direct
    /// route. Chromium must not initiate its own DNS or UDP transports.
    pub fn for_public_web(route: &Route<'_>) -> Result<Self, ForwardError> {
        Self::web(route, WebPolicy::PublicProbe)
    }

    /// An ordinary sandboxed page may reach intranet and loopback origins,
    /// including via an explicit proxy. The route is immutable for its life.
    pub fn for_browser_web(route: &Route<'_>) -> Result<Self, ForwardError> {
        Self::web(route, WebPolicy::Browser)
    }

    fn web(route: &Route<'_>, policy: WebPolicy) -> Result<Self, ForwardError> {
        let peer = match UpstreamProxy::from_route(route)? {
            Some(proxy) => Peer::WebProxy(proxy, policy),
            None => Peer::WebDirect(policy),
        };
        Self::listen(peer, None)
    }

    /// Start a forwarder for an explicit route. Returns `Ok(None)` for direct
    /// routes (no listener is created at all).
    pub fn start(route: &Route<'_>) -> Result<Option<Self>, ForwardError> {
        Self::start_restricted(route, None)
    }

    /// Require a fixed HTTP origin before challenging or connecting upstream.
    /// CONNECT, other authorities and non-GET requests are always denied.
    pub fn for_http_get(route: &Route<'_>, origin: &url::Url) -> Result<Self, ForwardError> {
        let guard = origin::HttpOrigin::new(origin)?;
        Self::start_restricted(route, Some(Arc::new(guard)))?
            .ok_or_else(|| proxy_failed("proxy-required"))
    }

    /// The isolated desktop's signed HTTP fixture has a virtual Host name.
    /// Map it only here, without ever asking the OS or CEF to resolve it.
    pub fn for_loopback_http_get(
        route: &Route<'_>,
        origin: &url::Url,
    ) -> Result<Self, ForwardError> {
        if !matches!(route, Route::Direct) || origin.host_str() != Some(LOOPBACK_DOCUMENT) {
            return Err(proxy_failed("proxy-origin"));
        }
        let port = origin
            .port()
            .filter(|port| *port >= 1024)
            .ok_or_else(|| proxy_failed("proxy-origin"))?;
        if forward::is_reserved_target("http", "127.0.0.1", port) {
            return Err(proxy_failed("proxy-origin"));
        }
        let mut document = origin.clone();
        document.set_fragment(None);
        let guard = origin::HttpOrigin::new(&document)?;
        let peer = std::net::SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        Self::listen(Peer::LoopbackHttp(peer), Some(Arc::new(guard)))
    }

    /// Restrict CONNECT to the verified HTTPS authority. The browser retains
    /// end-to-end TLS validation. No tunnel or plaintext fallback is permitted
    /// for another origin.
    pub fn for_https_tunnel(route: &Route<'_>, origin: &url::Url) -> Result<Self, ForwardError> {
        let guard = origin::HttpOrigin::tunnel(origin)?;
        Self::start_restricted(route, Some(Arc::new(guard)))?
            .ok_or_else(|| proxy_failed("proxy-required"))
    }

    /// Expose one explicit loopback TLS origin as an authenticated CONNECT
    /// endpoint. TLS remains end to end. Never resolve a client-supplied name.
    pub fn for_loopback_https(route: &Route<'_>, origin: &url::Url) -> Result<Self, ForwardError> {
        if !matches!(route, Route::Direct) || origin.host_str() != Some("127.0.0.1") {
            return Err(proxy_failed("proxy-origin"));
        }
        let port = origin
            .port()
            .filter(|port| *port >= 1024)
            .ok_or_else(|| proxy_failed("proxy-origin"))?;
        let guard = origin::HttpOrigin::tunnel(origin)?;
        let peer = std::net::SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        Self::listen(Peer::LoopbackTls(peer), Some(Arc::new(guard)))
    }

    pub fn denied_origin(&self) -> bool {
        self.restriction.as_ref().is_some_and(|r| r.denied())
    }

    fn start_restricted(
        route: &Route<'_>,
        restriction: Option<Arc<origin::HttpOrigin>>,
    ) -> Result<Option<Self>, ForwardError> {
        let Some(upstream) = UpstreamProxy::from_route(route)? else {
            return Ok(None);
        };
        Self::listen(Peer::Proxy(upstream), restriction).map(Some)
    }

    fn listen(
        upstream: Peer,
        restriction: Option<Arc<origin::HttpOrigin>>,
    ) -> Result<Self, ForwardError> {
        Self::listen_bound(upstream, restriction, None)
    }

    fn listen_bound(
        upstream: Peer,
        restriction: Option<Arc<origin::HttpOrigin>>,
        proof: Option<diagnostic::PeerProof>,
    ) -> Result<Self, ForwardError> {
        let std_listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| proxy_failed("proxy-bind"))?;
        std_listener
            .set_nonblocking(true)
            .map_err(|_| proxy_failed("proxy-bind"))?;
        let addr = std_listener
            .local_addr()
            .map_err(|_| proxy_failed("proxy-bind"))?;
        if !addr.ip().is_loopback() {
            return Err(proxy_failed("proxy-bind"));
        }
        let token = ProxyToken::generate();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let upstream = Arc::new(upstream);
        let task_token = Arc::new(diagnostic::Authentication {
            token: token.clone(),
            peer: proof,
        });
        let task_restriction = restriction.clone();
        let thread = std::thread::Builder::new()
            .name("taomni-browser-proxy".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(_) => {
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                runtime.block_on(async move {
                    let listener = match TcpListener::from_std(std_listener) {
                        Ok(listener) => {
                            let _ = ready_tx.send(true);
                            listener
                        }
                        Err(_) => {
                            let _ = ready_tx.send(false);
                            return;
                        }
                    };
                    accept_loop(
                        listener,
                        upstream,
                        task_token,
                        task_restriction,
                        shutdown_rx,
                    )
                    .await;
                    let _ = done_tx.send(());
                });
            })
            .map_err(|_| proxy_failed("proxy-thread"))?;
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(true) => {}
            _ => {
                let _ = shutdown_tx.send(true);
                return Err(proxy_failed("proxy-bind"));
            }
        }
        Ok(Self {
            restriction,
            addr,
            token,
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
            done: Some(done_rx),
        })
    }

    /// Proxy URI to hand to WebKit (`http://127.0.0.1:<port>`). Never contains
    /// credentials.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    #[allow(dead_code)]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn token(&self) -> &ProxyToken {
        &self.token
    }

    fn stop_inner(&mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(true);
        }
        if let Some(done) = self.done.take() {
            let _ = done.recv_timeout(SHUTDOWN_WAIT);
        }
        if let Some(thread) = self.thread.take() {
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

/// Running loopback sink used while the browser network gate is closed.
///
/// The gate closes on proxy failure, vault lock and route switch. WebKit is
/// pointed at this listener (through the manager proxy settings) and every
/// connection is accepted and immediately dropped without forwarding anywhere.
/// Dropping this value stops the listener; existing tunnels are closed when
/// the old [`LocalProxyForwarder`] is dropped. It creates no upstream sockets
/// and never falls back to direct egress.
pub struct BlockedForwarder {
    addr: SocketAddr,
    shutdown: Option<watch::Sender<bool>>,
    thread: Option<std::thread::JoinHandle<()>>,
    done: Option<std::sync::mpsc::Receiver<()>>,
}

impl BlockedForwarder {
    pub fn start() -> Result<Self, ForwardError> {
        let std_listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| proxy_failed("blocker-bind"))?;
        std_listener
            .set_nonblocking(true)
            .map_err(|_| proxy_failed("blocker-bind"))?;
        let addr = std_listener
            .local_addr()
            .map_err(|_| proxy_failed("blocker-bind"))?;
        if !addr.ip().is_loopback() {
            return Err(proxy_failed("blocker-bind"));
        }
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let thread = std::thread::Builder::new()
            .name("taomni-browser-blocker".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(_) => {
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                runtime.block_on(async move {
                    let listener = match TcpListener::from_std(std_listener) {
                        Ok(listener) => {
                            let _ = ready_tx.send(true);
                            listener
                        }
                        Err(_) => {
                            let _ = ready_tx.send(false);
                            return;
                        }
                    };
                    block_loop(listener, shutdown_rx).await;
                    let _ = done_tx.send(());
                });
            })
            .map_err(|_| proxy_failed("blocker-thread"))?;
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(true) => {}
            _ => {
                let _ = shutdown_tx.send(true);
                return Err(proxy_failed("blocker-bind"));
            }
        }
        Ok(Self {
            addr,
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
            done: Some(done_rx),
        })
    }

    /// Proxy URI handed to WebKit while blocked (`http://127.0.0.1:<port>`).
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    #[allow(dead_code)]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    fn stop_inner(&mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(true);
        }
        if let Some(done) = self.done.take() {
            let _ = done.recv_timeout(SHUTDOWN_WAIT);
        }
        if let Some(thread) = self.thread.take() {
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

impl Drop for BlockedForwarder {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Accept and immediately drop connections; nothing is read or forwarded.
async fn block_loop(listener: TcpListener, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _peer)) => drop(stream),
                    Err(_) => {
                        if *shutdown.borrow() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                }
            }
        }
    }
}

impl Drop for LocalProxyForwarder {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

async fn accept_loop(
    listener: TcpListener,
    upstream: Arc<Peer>,
    token: Arc<diagnostic::Authentication>,
    restriction: Option<Arc<origin::HttpOrigin>>,
    mut shutdown: watch::Receiver<bool>,
) {
    let slots = limits::Slots::new();
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            _ = tasks.join_next(), if !tasks.is_empty() => {}
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, peer)) => {
                        if !peer.ip().is_loopback() {
                            drop(stream);
                            continue;
                        }
                        let Some(held)=slots.reserve() else {
                            // No nonessential work or waiting queue when saturated.
                            let _=stream.try_write(b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                            continue;
                        };
                        let _ = stream.set_nodelay(true);
                        let upstream = upstream.clone();
                        let restriction = restriction.clone();
                        let token = token.clone();
                        let client_shutdown = shutdown.clone();
                        tasks.spawn(async move {
                            let _held=held;
                            let mut cancellation=client_shutdown.clone();
                            if *cancellation.borrow() { return; }
                            tokio::select! {
                                biased;
                                _=cancellation.changed()=>{},
                                _=tokio::time::timeout(limits::TOTAL,handle_client(stream, upstream, token, restriction, client_shutdown))=>{},
                            }
                        });
                    }
                    Err(_) => {
                        if *shutdown.borrow() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                }
            }
        }
    }
    // Do not report this route retired while a handler still owns its socket
    // or either connection permit.
    tasks.shutdown().await;
}

#[cfg(test)]
mod tests;
