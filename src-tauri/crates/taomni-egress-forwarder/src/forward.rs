//! Client-facing side of the loopback proxy: request head parsing, auth
//! challenge, native CONNECT tunnel and one framed, authorized plain-HTTP exchange.

use super::upstream::{connect_upstream, http_open_tunnel, socks5_open_tunnel};
use super::{
    CLIENT_GRACE, HEAD_TIMEOUT, MAX_HEAD_BYTES, Peer, UpstreamKind, basic_header,
    diagnostic::Authentication,
};
use crate::is_reserved_address;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use url::Url;

async fn respond(stream: &mut TcpStream, status: &str, extra: &[(&str, &str)]) {
    let mut text = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in extra {
        text.push_str(name);
        text.push_str(": ");
        text.push_str(value);
        text.push_str("\r\n");
    }
    text.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = stream.write_all(text.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn respond_407(stream: &mut TcpStream, realm: &str) {
    respond(
        stream,
        "407 Proxy Authentication Required",
        &[("Proxy-Authenticate", &format!("Basic realm=\"{realm}\""))],
    )
    .await;
}

pub(super) async fn read_head(
    stream: &mut TcpStream,
    max: usize,
) -> std::io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let deadline = tokio::time::Instant::now() + HEAD_TIMEOUT;
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = find_head_end(&buffer) {
            if end > max {
                return Ok(None);
            }
            let head = buffer[..end].to_vec();
            let leftover = buffer[end..].to_vec();
            return Ok(Some((head, leftover)));
        }
        if buffer.len() >= max {
            return Ok(None);
        }
        let read = tokio::time::timeout_at(deadline, stream.read(&mut chunk))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "head-timeout"))??;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
        return Some(index + 4);
    }
    buffer
        .windows(2)
        .position(|window| window == b"\n\n")
        .map(|index| index + 2)
}

pub(super) fn host_without_brackets(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

fn host_for_url(host: &str) -> String {
    let bare = host_without_brackets(host);
    if bare.contains(':') {
        format!("[{bare}]")
    } else {
        bare.to_string()
    }
}

/// Whether a proxy target is an application-internal or reserved endpoint that
/// must never be contacted, even for subresource requests that bypass
/// navigation policy.
pub(super) fn is_reserved_target(scheme: &str, host: &str, port: u16) -> bool {
    let Ok(url) = Url::parse(&format!("{scheme}://{}:{port}/", host_for_url(host))) else {
        return true;
    };
    is_reserved_address(&url)
}

/// Plain HTTP proxy request target. Only `http://` absolute URIs are accepted;
/// HTTPS traffic must arrive through CONNECT.
pub(super) struct PlainTarget {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) path_and_query: String,
    pub(super) absolute: String,
    pub(super) authority: String,
}

pub(super) fn parse_plain_target(target: &str) -> Option<PlainTarget> {
    if target.contains(['\\', '#']) || target.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = Url::parse(target).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = host_without_brackets(url.host_str()?).to_string();
    if host.is_empty() {
        return None;
    }
    let port = url.port_or_known_default().unwrap_or(80);
    let mut path_and_query = url.path().to_string();
    if path_and_query.is_empty() {
        path_and_query.push('/');
    }
    if let Some(query) = url.query() {
        path_and_query.push('?');
        path_and_query.push_str(query);
    }
    Some(PlainTarget {
        host,
        port,
        path_and_query,
        absolute: url.as_str().to_string(),
        authority: url[url::Position::BeforeHost..url::Position::AfterPort].to_string(),
    })
}

/// Parse a CONNECT authority (`host:port`, `[v6]:port`). Returns `None` for
/// malformed authorities, embedded credentials, paths or non-authority input.
/// A bare host without an explicit port is rejected.
pub(super) fn parse_connect_target(target: &str) -> Option<(String, u16)> {
    if target.contains("://")
        || target.contains(['/', '\\'])
        || target.contains('?')
        || target.contains('#')
        || target.contains('@')
        || target
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    // CONNECT targets must carry an explicit port, but `url::Url` omits a port
    // equal to the scheme default (`https://host:443/`.port() == None). Detect
    // the colon in the raw authority, then let the parser provide the value.
    let has_explicit_port = if let Some(rest) = target.strip_prefix('[') {
        let end = rest.find(']')?;
        rest[end + 1..]
            .strip_prefix(':')
            .is_some_and(|port| !port.is_empty())
    } else if target.contains(':') {
        let (host, port) = target.rsplit_once(':')?;
        !host.is_empty() && !host.contains(':') && !port.is_empty()
    } else {
        false
    };
    if !has_explicit_port {
        return None;
    }
    let url = Url::parse(&format!("https://{target}/")).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = host_without_brackets(url.host_str()?).to_string();
    if host.is_empty() {
        return None;
    }
    let port = url.port_or_known_default()?;
    if port == 0 {
        return None;
    }
    Some((host, port))
}

async fn relay(client: TcpStream, upstream: TcpStream, mut shutdown: watch::Receiver<bool>) {
    let (client_read, client_write) = client.into_split();
    let (upstream_read, upstream_write) = upstream.into_split();
    let progress = super::limits::Activity::new();
    let client_to_upstream = progress.pump(client_read, upstream_write);
    let upstream_to_client = progress.pump(upstream_read, client_write);
    let idle = progress.idle();
    tokio::pin!(idle);
    tokio::pin!(client_to_upstream);
    tokio::pin!(upstream_to_client);
    let mut client_done = false;
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            _ = &mut idle => break,
            _ = &mut client_to_upstream, if !client_done => { client_done = true; }
            _ = &mut upstream_to_client => break,
        }
        if client_done {
            // Client half-closed: give the upstream a bounded grace period to
            // drain the response, then close the tunnel.
            tokio::select! {
                biased;
                _ = shutdown.changed() => break,
                _ = &mut idle => break,
                _ = &mut upstream_to_client => break,
                _ = tokio::time::sleep(CLIENT_GRACE) => break,
            }
        }
    }
}

async fn connect_loopback(peer: std::net::SocketAddrV4) -> std::io::Result<TcpStream> {
    tokio::time::timeout(super::CONNECT_TIMEOUT, TcpStream::connect(peer))
        .await
        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
}

pub(super) async fn handle_client(
    mut client: TcpStream,
    upstream: Arc<Peer>,
    token: Arc<Authentication>,
    restriction: Option<Arc<super::origin::HttpOrigin>>,
    shutdown: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let Some((head, client_leftover)) = read_head(&mut client, MAX_HEAD_BYTES).await? else {
        respond(&mut client, "400 Bad Request", &[]).await;
        return Ok(());
    };
    let Some((parsed, upgrade)) = taomni_browser_http1::read_admission_with_upgrade(&head) else {
        respond(&mut client, "400 Bad Request", &[]).await;
        return Ok(());
    };
    if let Some(scope) = &restriction
        && !scope.admits(&parsed.method, &parsed.target, upgrade)
    {
        respond(&mut client, "403 Forbidden", &[]).await;
        return Ok(());
    }
    // Ordinary listeners require the random wire token. An isolated
    // diagnostic listener accepts only a host-proven token for this socket.
    if !token.permits(parsed.proxy_authorization.as_deref(), &client) {
        if token.peer.is_some() {
            respond(&mut client, "403 Forbidden", &[]).await;
        } else {
            respond_407(&mut client, &token.token.realm).await;
        }
        return Ok(());
    }
    let policy = match upstream.as_ref() {
        Peer::WebDirect(policy) | Peer::WebProxy(_, policy) => Some(*policy),
        _ => None,
    };

    if parsed.method == "CONNECT" {
        let Some((host, port)) = parse_connect_target(&parsed.target) else {
            respond(&mut client, "400 Bad Request", &[]).await;
            return Ok(());
        };
        if is_reserved_target("https", &host, port)
            || policy.is_some_and(|p| !p.accepts(&host, port))
        {
            respond(&mut client, "403 Forbidden", &[]).await;
            return Ok(());
        }
        let mut handshake = match &restriction {
            Some(scope) => Some(scope.tunnel_failed.lock().await),
            None => None,
        };
        if handshake.as_deref() == Some(&true) {
            drop(handshake);
            respond(&mut client, "502 Bad Gateway", &[]).await;
            return Ok(());
        }
        let result = match upstream.as_ref() {
            Peer::LoopbackHttp(_) => {
                respond(&mut client, "403 Forbidden", &[]).await;
                return Ok(());
            }
            Peer::LoopbackTls(peer) => {
                if restriction.is_none() || host != "127.0.0.1" || port != peer.port() {
                    respond(&mut client, "403 Forbidden", &[]).await;
                    return Ok(());
                }
                // The address was fixed before the listener opened. The
                // client can neither pick the socket nor trigger a DNS lookup.
                connect_loopback(*peer)
                    .await
                    .map(|stream| (stream, Vec::new()))
            }
            Peer::WebDirect(policy) => super::public_connect::open(&host, port, *policy)
                .await
                .map(|stream| (stream, Vec::new())),
            Peer::Proxy(proxy) | Peer::WebProxy(proxy, _) => match proxy.kind {
                UpstreamKind::Http => {
                    http_open_tunnel(proxy, &format!("{}:{port}", host_for_url(&host))).await
                }
                UpstreamKind::Socks5 => socks5_open_tunnel(proxy, &host, port)
                    .await
                    .map(|stream| (stream, Vec::new())),
            },
        };
        let Ok((mut upstream_stream, upstream_leftover)) = result else {
            // A pinned CEF session must finish with a tunnel failure. EOF
            // looks like an empty origin response and can cause retries.
            // Never expose proxy headers or error bodies to the renderer.
            if let Some(failed) = handshake.as_deref_mut() {
                *failed = true;
                drop(handshake);
                respond(&mut client, "502 Bad Gateway", &[]).await;
            } else if policy.is_some() {
                respond(&mut client, "502 Bad Gateway", &[]).await;
            }
            // Other clients, including WebKit, expect a transport failure.
            return Ok(());
        };
        drop(handshake);
        if !matches!(
            tokio::time::timeout(
                HEAD_TIMEOUT,
                client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n"),
            )
            .await,
            Ok(Ok(()))
        ) {
            return Ok(());
        }
        if !client_leftover.is_empty()
            && !matches!(
                tokio::time::timeout(HEAD_TIMEOUT, upstream_stream.write_all(&client_leftover))
                    .await,
                Ok(Ok(()))
            )
        {
            return Ok(());
        }
        if !upstream_leftover.is_empty()
            && !matches!(
                tokio::time::timeout(HEAD_TIMEOUT, client.write_all(&upstream_leftover)).await,
                Ok(Ok(()))
            )
        {
            return Ok(());
        }
        relay(client, upstream_stream, shutdown).await;
        return Ok(());
    }

    // Plain HTTP: only absolute `http://` URIs are accepted (WebKit sends
    // `GET http://host/path HTTP/1.1` through an HTTP proxy).
    let Some(target) = parse_plain_target(&parsed.target) else {
        respond(&mut client, "400 Bad Request", &[]).await;
        return Ok(());
    };
    if is_reserved_target("http", &target.host, target.port)
        || policy.is_some_and(|p| !p.accepts(&target.host, target.port))
    {
        respond(&mut client, "403 Forbidden", &[]).await;
        return Ok(());
    }
    let (stream, destination, auth) = match upstream.as_ref() {
        Peer::LoopbackHttp(peer)
            if restriction.is_some()
                && target.host == super::LOOPBACK_DOCUMENT
                && target.port == peer.port()
                && !is_reserved_target("http", "127.0.0.1", target.port) =>
        {
            let Ok(stream) = connect_loopback(*peer).await else {
                return Ok(());
            };
            (stream, target.path_and_query, None)
        }
        Peer::LoopbackHttp(_) | Peer::LoopbackTls(_) => {
            respond(&mut client, "403 Forbidden", &[]).await;
            return Ok(());
        }
        Peer::WebDirect(policy) => {
            let Ok(stream) = super::public_connect::open(&target.host, target.port, *policy).await
            else {
                respond(&mut client, "502 Bad Gateway", &[]).await;
                return Ok(());
            };
            (stream, target.path_and_query, None)
        }
        Peer::Proxy(upstream) | Peer::WebProxy(upstream, _)
            if upstream.kind == UpstreamKind::Http =>
        {
            let Ok(stream) = connect_upstream(upstream).await else {
                return Ok(()); // native load failure; no alternate route or host-built document
            };
            let auth = upstream
                .has_credentials()
                .then(|| basic_header(&upstream.username, &upstream.password));
            (stream, target.absolute, auth)
        }
        Peer::Proxy(upstream) | Peer::WebProxy(upstream, _) => {
            let Ok(stream) = socks5_open_tunnel(upstream, &target.host, target.port).await else {
                return Ok(()); // native load failure; no alternate route or host-built document
            };
            (stream, target.path_and_query, None)
        }
    };
    let mut prefix = head;
    prefix.extend_from_slice(&client_leftover);
    let activity = Arc::new(super::limits::Activity::new());
    let progress = activity.clone();
    let route = taomni_browser_http1::Admitted {
        method: parsed.method,
        submitted_target: parsed.target,
        canonical_destination: destination,
        canonical_authority: target.authority,
        upstream_proxy_auth: auth,
    };
    let exchange = taomni_browser_http1::exchange_tcp(
        client,
        stream,
        prefix,
        route,
        Arc::new(move || progress.touch()),
    );
    let mut cancelled = shutdown;
    tokio::select! {
        biased;
        _ = cancelled.changed()=> Ok(()),
        _ = activity.idle()=> Ok(()),
        result = exchange=> result,
    }
}
