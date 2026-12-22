//! Client-facing side of the loopback proxy: request head parsing, auth
//! challenge, CONNECT/plain-HTTP dispatch and transparent byte relay.

use super::upstream::{connect_upstream, http_open_tunnel, socks5_open_tunnel};
use super::{
    AUTH_REALM, CLIENT_GRACE, HEAD_TIMEOUT, MAX_HEAD_BYTES, ProxyToken, UpstreamKind,
    UpstreamProxy, basic_header,
};
use crate::browser::policy;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use url::Url;

struct RequestHead {
    method: String,
    target: String,
    version: String,
    headers: Vec<(String, String)>,
}

fn parse_head(head: &[u8]) -> Option<RequestHead> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split('\n').map(|line| line.trim_end_matches('\r'));
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let version = parts.next().unwrap_or("HTTP/1.1").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            headers.push((name.to_string(), value.trim().to_string()));
        }
    }
    Some(RequestHead {
        method,
        target,
        version,
        headers,
    })
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn rewrite_head(first_line: &str, headers: &[(String, String)]) -> Vec<u8> {
    let mut out = String::new();
    out.push_str(first_line);
    out.push_str("\r\n");
    for (name, value) in headers {
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    out.into_bytes()
}

fn strip_headers(headers: &[(String, String)], names: &[&str]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(name, _)| !names.iter().any(|drop| name.eq_ignore_ascii_case(drop)))
        .cloned()
        .collect()
}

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

async fn respond_407(stream: &mut TcpStream) {
    respond(
        stream,
        "407 Proxy Authentication Required",
        &[(
            "Proxy-Authenticate",
            &format!("Basic realm=\"{AUTH_REALM}\""),
        )],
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
    policy::is_reserved_address(&url)
}

/// Plain HTTP proxy request target. Only `http://` absolute URIs are accepted;
/// HTTPS traffic must arrive through CONNECT.
pub(super) struct PlainTarget {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) path_and_query: String,
}

pub(super) fn parse_plain_target(target: &str) -> Option<PlainTarget> {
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
    })
}

/// Parse a CONNECT authority (`host:port`, `[v6]:port`). Returns `None` for
/// malformed authorities, embedded credentials, paths or non-authority input.
/// A bare host without an explicit port is rejected.
pub(super) fn parse_connect_target(target: &str) -> Option<(String, u16)> {
    if target.contains("://")
        || target.contains('/')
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

pub(super) async fn handle_client(
    mut client: TcpStream,
    upstream: Arc<UpstreamProxy>,
    token: Arc<ProxyToken>,
    shutdown: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let Some((head, client_leftover)) = read_head(&mut client, MAX_HEAD_BYTES).await? else {
        respond(&mut client, "400 Bad Request", &[]).await;
        return Ok(());
    };
    let Some(parsed) = parse_head(&head) else {
        respond(&mut client, "400 Bad Request", &[]).await;
        return Ok(());
    };
    // Every request must carry this forwarder's random token; otherwise answer
    // the standard 407 challenge so WebKit can supply it via `authenticate`.
    let authorized = header_value(&parsed.headers, "proxy-authorization")
        .is_some_and(|value| token.matches_basic(value));
    if !authorized {
        respond_407(&mut client).await;
        return Ok(());
    }

    if parsed.method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = parse_connect_target(&parsed.target) else {
            respond(&mut client, "400 Bad Request", &[]).await;
            return Ok(());
        };
        if is_reserved_target("https", &host, port) {
            respond(&mut client, "403 Forbidden", &[]).await;
            return Ok(());
        }
        let (mut upstream_stream, upstream_leftover) = match upstream.kind {
            UpstreamKind::Http => match http_open_tunnel(&upstream, &parsed.target).await {
                Ok(pair) => pair,
                Err(_) => {
                    // Fail closed by closing the client connection without an
                    // HTTP response: WebKit then reports load-failed and the
                    // trusted browser error view (PROXY_FAILED) is shown rather
                    // than a bare proxy 502 page.
                    return Ok(());
                }
            },
            UpstreamKind::Socks5 => match socks5_open_tunnel(&upstream, &host, port).await {
                Ok(stream) => (stream, Vec::new()),
                Err(_) => {
                    respond(&mut client, "502 Bad Gateway", &[]).await;
                    return Ok(());
                }
            },
        };
        if tokio::time::timeout(
            HEAD_TIMEOUT,
            client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n"),
        )
        .await
        .is_err()
        {
            return Ok(());
        }
        if !client_leftover.is_empty()
            && tokio::time::timeout(HEAD_TIMEOUT, upstream_stream.write_all(&client_leftover))
                .await
                .is_err()
        {
            return Ok(());
        }
        if !upstream_leftover.is_empty()
            && tokio::time::timeout(HEAD_TIMEOUT, client.write_all(&upstream_leftover))
                .await
                .is_err()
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
    if is_reserved_target("http", &target.host, target.port) {
        respond(&mut client, "403 Forbidden", &[]).await;
        return Ok(());
    }
    let upgrade = header_value(&parsed.headers, "upgrade").is_some();
    match upstream.kind {
        UpstreamKind::Http => {
            let Ok(mut upstream_stream) = connect_upstream(&upstream).await else {
                // Close without a response so WebKit surfaces a proxy load
                // failure (trusted error view) instead of a 502 page.
                return Ok(());
            };
            let mut headers = strip_headers(
                &parsed.headers,
                &["proxy-authorization", "proxy-connection"],
            );
            if upstream.has_credentials() {
                headers.push((
                    "Proxy-Authorization".into(),
                    basic_header(&upstream.username, &upstream.password),
                ));
            }
            let first_line = format!("{} {} {}", parsed.method, parsed.target, parsed.version);
            let rewritten = rewrite_head(&first_line, &headers);
            let mut request = Vec::with_capacity(rewritten.len() + client_leftover.len());
            request.extend_from_slice(&rewritten);
            request.extend_from_slice(&client_leftover);
            if tokio::time::timeout(HEAD_TIMEOUT, upstream_stream.write_all(&request))
                .await
                .is_err()
            {
                return Ok(());
            }
            relay(client, upstream_stream, shutdown).await;
        }
        UpstreamKind::Socks5 => {
            let Ok(mut upstream_stream) =
                socks5_open_tunnel(&upstream, &target.host, target.port).await
            else {
                respond(&mut client, "502 Bad Gateway", &[]).await;
                return Ok(());
            };
            let mut headers = strip_headers(
                &parsed.headers,
                &["proxy-authorization", "proxy-connection", "connection"],
            );
            if upgrade {
                if let Some(connection) = header_value(&parsed.headers, "connection") {
                    headers.push(("Connection".into(), connection.to_string()));
                }
            } else {
                headers.push(("Connection".into(), "close".into()));
            }
            let first_line = format!(
                "{} {} {}",
                parsed.method, target.path_and_query, parsed.version
            );
            let rewritten = rewrite_head(&first_line, &headers);
            let mut request = Vec::with_capacity(rewritten.len() + client_leftover.len());
            request.extend_from_slice(&rewritten);
            request.extend_from_slice(&client_leftover);
            if tokio::time::timeout(HEAD_TIMEOUT, upstream_stream.write_all(&request))
                .await
                .is_err()
            {
                return Ok(());
            }
            relay(client, upstream_stream, shutdown).await;
        }
    }
    Ok(())
}
