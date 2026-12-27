//! Unit tests for the loopback proxy forwarder. Mock upstream servers are
//! plain TCP listeners on 127.0.0.1; the forwarder runs on its own thread, so
//! these tests need no Tokio runtime and exercise real sockets.

use super::forward::*;
use super::*;
use crate::browser::network::{EgressMode, ResolvedEgress};
use crate::proxy::ResolvedProxy;
use base64::Engine;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const IO_TIMEOUT: Duration = Duration::from_secs(8);

fn route(kind: &str, host: &str, port: u16, user: &str, pass: &str) -> ResolvedEgress {
    ResolvedEgress {
        mode: EgressMode::Custom,
        proxy: Some(ResolvedProxy {
            kind: kind.into(),
            host: host.into(),
            port,
            username: user.into(),
            password: pass.into(),
        }),
        label: "test".into(),
        version: "test".into(),
    }
}

fn basic(user: &str, pass: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    format!("Basic {encoded}")
}

fn token_header(forwarder: &LocalProxyForwarder) -> String {
    let token = forwarder.token();
    basic(&token.username, &token.password)
}

fn spawn_server<F>(handler: F) -> SocketAddr
where
    F: Fn(std::net::TcpStream) + Send + Sync + 'static,
{
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let handler = handler.clone();
            std::thread::spawn(move || handler(stream));
        }
    });
    addr
}

fn read_head_blocking(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..index + 4]).into_owned();
            let leftover = buffer[index + 4..].to_vec();
            return (head, leftover);
        }
        let read = stream.read(&mut chunk).expect("read head");
        if read == 0 {
            return (String::from_utf8_lossy(&buffer).into_owned(), Vec::new());
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
}

fn read_exact_blocking(stream: &mut std::net::TcpStream, len: usize) -> Vec<u8> {
    stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
    let mut buffer = vec![0u8; len];
    stream.read_exact(&mut buffer).expect("read exact");
    buffer
}

fn read_to_end_blocking(stream: &mut std::net::TcpStream) -> Vec<u8> {
    stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(_) => break,
        }
    }
    buffer
}

fn connect_blocking(addr: SocketAddr) -> std::net::TcpStream {
    let started = Instant::now();
    loop {
        match std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
            Ok(stream) => {
                stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
                return stream;
            }
            Err(error) if started.elapsed() < Duration::from_secs(3) => {
                let _ = error;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("connect forwarder: {error}"),
        }
    }
}

fn status_code(head: &str) -> &str {
    head.lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
}

#[test]
fn http_upstream_connect_challenges_token_then_sends_basic_auth() {
    let (obs_tx, obs_rx) = mpsc::channel::<String>();
    let upstream_addr = spawn_server(move |mut stream| {
        let (head, _leftover) = read_head_blocking(&mut stream);
        let obs_tx = obs_tx.clone();
        let _ = obs_tx.send(head.clone());
        if head.starts_with("CONNECT example.test:443") {
            stream
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .unwrap();
            let ping = read_exact_blocking(&mut stream, 4);
            if ping == b"ping" {
                let _ = stream.write_all(b"pong");
            }
            let _ = stream.flush();
        }
    });
    let forwarder = LocalProxyForwarder::start(&route(
        "http",
        "127.0.0.1",
        upstream_addr.port(),
        "up",
        "secret",
    ))
    .unwrap()
    .expect("forwarder");
    assert!(forwarder.addr().ip().is_loopback());
    assert_eq!(forwarder.url(), format!("http://{}", forwarder.addr()));
    assert!(!forwarder.url().contains("up"));

    // First attempt without credentials is challenged with a 407 + realm so
    // WebKit's `authenticate` handler can supply the in-memory token.
    let mut unauthenticated = connect_blocking(forwarder.addr());
    unauthenticated
        .write_all(b"CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\n\r\n")
        .unwrap();
    let (challenge, _) = read_head_blocking(&mut unauthenticated);
    assert_eq!(status_code(&challenge), "407");
    assert!(challenge.contains(&format!(
        "Proxy-Authenticate: Basic realm=\"{}\"",
        forwarder.token().realm
    )));
    assert!(!challenge.contains(&forwarder.token().username));
    assert!(!challenge.contains(&forwarder.token().password));

    // WebKit retries with the token; the forwarder adds upstream auth.
    let mut client = connect_blocking(forwarder.addr());
    let request = format!(
        "CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    client.write_all(request.as_bytes()).unwrap();
    let (established, _) = read_head_blocking(&mut client);
    assert_eq!(status_code(&established), "200");
    client.write_all(b"ping").unwrap();
    assert_eq!(read_exact_blocking(&mut client, 4), b"pong");

    let observed = obs_rx.recv_timeout(IO_TIMEOUT).expect("upstream CONNECT");
    assert!(observed.starts_with("CONNECT example.test:443 HTTP/1.1"));
    assert!(observed.contains(&format!("Proxy-Authorization: {}", basic("up", "secret"))));
    assert!(!observed.contains(&forwarder.token().username));
}

#[test]
fn plain_http_via_http_upstream_forwards_absolute_uri_and_blocks_reserved() {
    let (obs_tx, obs_rx) = mpsc::channel::<String>();
    let hits = Arc::new(AtomicUsize::new(0));
    let server_hits = hits.clone();
    let upstream_addr = spawn_server(move |mut stream| {
        server_hits.fetch_add(1, Ordering::SeqCst);
        let (head, _leftover) = read_head_blocking(&mut stream);
        let _ = obs_tx.send(head);
        let body = b"hello from upstream";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.write_all(body);
        let _ = stream.flush();
    });
    let forwarder = LocalProxyForwarder::start(&route(
        "http",
        "127.0.0.1",
        upstream_addr.port(),
        "up",
        "secret",
    ))
    .unwrap()
    .expect("forwarder");

    let mut client = connect_blocking(forwarder.addr());
    let request = format!(
        "GET http://example.test/path?q=1 HTTP/1.1\r\nHost: example.test\r\nProxy-Connection: keep-alive\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    client.write_all(request.as_bytes()).unwrap();
    let response = String::from_utf8_lossy(&read_to_end_blocking(&mut client)).into_owned();
    assert!(response.contains("200 OK"), "response: {response}");
    assert!(response.contains("hello from upstream"));

    let observed = obs_rx.recv_timeout(IO_TIMEOUT).expect("upstream request");
    assert!(observed.starts_with("GET http://example.test/path?q=1 HTTP/1.1"));
    assert!(observed.contains(&format!("Proxy-Authorization: {}", basic("up", "secret"))));
    assert!(!observed.contains(&forwarder.token().username));
    assert!(!observed.to_ascii_lowercase().contains("proxy-connection"));

    // Reserved application-internal targets are refused before any upstream
    // connection is attempted (defense in depth for subresource requests).
    let hits_before = hits.load(Ordering::SeqCst);
    let mut reserved = connect_blocking(forwarder.addr());
    let request = format!(
        "GET http://tauri.localhost/ipc HTTP/1.1\r\nHost: tauri.localhost\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    reserved.write_all(request.as_bytes()).unwrap();
    let (forbidden, _) = read_head_blocking(&mut reserved);
    assert_eq!(status_code(&forbidden), "403");
    assert_eq!(hits.load(Ordering::SeqCst), hits_before);

    // A CONNECT to a reserved host is refused the same way.
    let mut reserved_connect = connect_blocking(forwarder.addr());
    let request = format!(
        "CONNECT localhost:1980 HTTP/1.1\r\nHost: localhost:1980\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    reserved_connect.write_all(request.as_bytes()).unwrap();
    let (forbidden, _) = read_head_blocking(&mut reserved_connect);
    assert_eq!(status_code(&forbidden), "403");
    assert_eq!(hits.load(Ordering::SeqCst), hits_before);
}

/// Minimal RFC 1928/1929 mock SOCKS5 server that authenticates `su`/`sp` and
/// records each CONNECT target. It either echoes bytes (tunnel mode) or
/// replays a fixed HTTP response (plain-http mode).
struct SocksObserved {
    events: Arc<Mutex<Vec<String>>>,
}

fn spawn_socks5_server(
    user: &'static str,
    pass: &'static str,
    tunnel_echo: bool,
) -> (SocketAddr, SocksObserved) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let server_events = events.clone();
    let addr = spawn_server(move |mut stream| {
        stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        let mut header = [0u8; 2];
        if stream.read_exact(&mut header).is_err() {
            return;
        }
        let mut methods = vec![0u8; header[1] as usize];
        let _ = stream.read_exact(&mut methods);
        server_events
            .lock()
            .unwrap()
            .push(format!("methods={methods:?}"));
        // Require username/password auth (0x02) and reject when not offered.
        if !methods.contains(&0x02) {
            let _ = stream.write_all(&[0x05, 0xff]);
            return;
        }
        let _ = stream.write_all(&[0x05, 0x02]);
        let mut auth_head = [0u8; 2];
        if stream.read_exact(&mut auth_head).is_err() || auth_head[0] != 0x01 {
            return;
        }
        let mut auth_user = vec![0u8; auth_head[1] as usize];
        let _ = stream.read_exact(&mut auth_user);
        let mut plen = [0u8; 1];
        let _ = stream.read_exact(&mut plen);
        let mut auth_pass = vec![0u8; plen[0] as usize];
        let _ = stream.read_exact(&mut auth_pass);
        let ok = auth_user == user.as_bytes() && auth_pass == pass.as_bytes();
        server_events
            .lock()
            .unwrap()
            .push(format!("auth={}", String::from_utf8_lossy(&auth_user)));
        let _ = stream.write_all(&[0x01, if ok { 0x00 } else { 0x01 }]);
        if !ok {
            return;
        }
        let mut req = [0u8; 4];
        if stream.read_exact(&mut req).is_err() || req[0] != 0x05 || req[1] != 0x01 {
            return;
        }
        let target = match req[3] {
            0x01 => {
                let mut ip = [0u8; 4];
                let _ = stream.read_exact(&mut ip);
                std::net::Ipv4Addr::from(ip).to_string()
            }
            0x04 => {
                let mut ip = [0u8; 16];
                let _ = stream.read_exact(&mut ip);
                std::net::Ipv6Addr::from(ip).to_string()
            }
            0x03 => {
                let mut len = [0u8; 1];
                let _ = stream.read_exact(&mut len);
                let mut host = vec![0u8; len[0] as usize];
                let _ = stream.read_exact(&mut host);
                String::from_utf8_lossy(&host).into_owned()
            }
            _ => return,
        };
        let mut port = [0u8; 2];
        let _ = stream.read_exact(&mut port);
        let port = u16::from_be_bytes(port);
        server_events
            .lock()
            .unwrap()
            .push(format!("connect={target}:{port}"));
        // Success reply with a dummy IPv4 bound address.
        let _ = stream.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0]);
        if tunnel_echo {
            let mut buffer = [0u8; 64];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if stream.write_all(&buffer[..read]).is_err() {
                            break;
                        }
                    }
                }
            }
        } else {
            let (head, _leftover) = read_head_blocking(&mut stream);
            server_events
                .lock()
                .unwrap()
                .push(format!("http_head={head:?}"));
            let body = b"hello via socks";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        }
    });
    (addr, SocksObserved { events })
}

#[test]
fn socks5_upstream_authenticates_and_tunnels_connect() {
    let (socks_addr, observed) = spawn_socks5_server("su", "sp", true);
    let forwarder =
        LocalProxyForwarder::start(&route("socks5", "127.0.0.1", socks_addr.port(), "su", "sp"))
            .unwrap()
            .expect("forwarder");

    let mut client = connect_blocking(forwarder.addr());
    let request = format!(
        "CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    client.write_all(request.as_bytes()).unwrap();
    let (established, _) = read_head_blocking(&mut client);
    assert_eq!(status_code(&established), "200");
    client.write_all(b"ping").unwrap();
    // The mock SOCKS5 tunnel is a byte echo, so the same bytes come back
    // through the tunnel (proves both directions survived CONNECT+auth).
    assert_eq!(read_exact_blocking(&mut client, 4), b"ping");

    let events = observed.events.lock().unwrap().clone();
    assert!(
        events.iter().any(|event| event == "methods=[0, 2]"),
        "{events:?}"
    );
    assert!(events.iter().any(|event| event == "auth=su"), "{events:?}");
    assert!(
        events
            .iter()
            .any(|event| event == "connect=example.test:443"),
        "{events:?}"
    );
    // The target hostname is sent as a domain so the proxy resolves DNS.
    assert!(!events.iter().any(|event| event.contains("127.0.0.1:443")));
}

#[test]
fn plain_http_via_socks5_rewrites_origin_form_and_closes_connection() {
    let (socks_addr, observed) = spawn_socks5_server("su", "sp", false);
    let forwarder =
        LocalProxyForwarder::start(&route("socks5", "127.0.0.1", socks_addr.port(), "su", "sp"))
            .unwrap()
            .expect("forwarder");

    let mut client = connect_blocking(forwarder.addr());
    let request = format!(
        "GET http://example.test/path?q=1 HTTP/1.1\r\nHost: example.test\r\nProxy-Authorization: {}\r\nProxy-Connection: keep-alive\r\n\r\n",
        token_header(&forwarder)
    );
    client.write_all(request.as_bytes()).unwrap();
    let response = String::from_utf8_lossy(&read_to_end_blocking(&mut client)).into_owned();
    assert!(response.contains("200 OK"), "response: {response}");
    assert!(response.contains("hello via socks"));

    let events = observed.events.lock().unwrap().clone();
    assert!(
        events
            .iter()
            .any(|event| event == "connect=example.test:80"),
        "{events:?}"
    );
    let head = events
        .iter()
        .find(|event| event.starts_with("http_head="))
        .unwrap_or_else(|| panic!("missing origin-form head in {events:?}"));
    assert!(head.contains("GET /path?q=1 HTTP/1.1"), "{head}");
    assert!(!head.contains("example.test/path?q=1"), "{head}");
    assert!(
        !head.to_ascii_lowercase().contains("proxy-authorization"),
        "{head}"
    );
    assert!(head.contains("Connection: close"), "{head}");
}

#[test]
fn socks5_auth_failure_closes_client_without_synthetic_document_or_fallback() {
    let (socks_addr, _observed) = spawn_socks5_server("su", "sp", true);
    let forwarder = LocalProxyForwarder::start(&route(
        "socks5",
        "127.0.0.1",
        socks_addr.port(),
        "su",
        "WRONG",
    ))
    .unwrap()
    .expect("forwarder");
    let mut client = connect_blocking(forwarder.addr());
    let request = format!(
        "CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    client.write_all(request.as_bytes()).unwrap();
    let mut wire = Vec::new();
    client.read_to_end(&mut wire).unwrap();
    assert!(
        wire.is_empty(),
        "SOCKS rejection is a transport failure, not a page or a retry"
    );
}

#[test]
fn shutdown_closes_listener_and_active_tunnel() {
    let upstream_addr = spawn_server(|mut stream| {
        let _ = read_head_blocking(&mut stream);
        let _ = stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
        let mut buffer = [0u8; 64];
        while let Ok(read) = stream.read(&mut buffer) {
            if read == 0 || stream.write_all(&buffer[..read]).is_err() {
                break;
            }
        }
    });
    let forwarder =
        LocalProxyForwarder::start(&route("http", "127.0.0.1", upstream_addr.port(), "", ""))
            .unwrap()
            .expect("forwarder");
    let addr = forwarder.addr();
    let mut client = connect_blocking(addr);
    let request = format!(
        "CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(&forwarder)
    );
    client.write_all(request.as_bytes()).unwrap();
    let (established, _) = read_head_blocking(&mut client);
    assert_eq!(status_code(&established), "200");
    client.write_all(b"ping").unwrap();
    assert_eq!(read_exact_blocking(&mut client, 4), b"ping");

    let started = Instant::now();
    drop(forwarder);
    assert!(started.elapsed() < Duration::from_secs(4));
    // The active tunnel is closed: the client observes EOF.
    let tail = read_to_end_blocking(&mut client);
    assert!(
        tail.is_empty(),
        "unexpected tunnel data after shutdown: {tail:?}"
    );
    // The listener is closed: new connections fail.
    std::thread::sleep(Duration::from_millis(100));
    let refused = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300));
    assert!(
        refused.is_err(),
        "forwarder listener still accepting after drop"
    );
}

#[test]
fn direct_route_creates_no_listener_and_invalid_routes_fail_closed() {
    let direct = ResolvedEgress::direct(EgressMode::None);
    assert!(LocalProxyForwarder::start(&direct).unwrap().is_none());
    assert!(UpstreamProxy::from_resolved(&direct).unwrap().is_none());

    for bad in [
        route("ftp", "127.0.0.1", 8080, "", ""),
        route("http", "", 8080, "", ""),
        route("http", "bad host", 8080, "", ""),
        route("http", "127.0.0.1", 0, "", ""),
    ] {
        let error = LocalProxyForwarder::start(&bad).err().expect("must fail");
        assert_eq!(error.code, ErrorCode::ProxyFailed);
        assert!(error.retryable);
        assert!(error.message.is_none());
        assert!(error.detail_id.as_deref().unwrap().starts_with("proxy-"));
    }
}

#[test]
fn target_parsing_and_token_matching_are_strict() {
    assert_eq!(
        parse_connect_target("example.test:443"),
        Some(("example.test".into(), 443))
    );
    assert_eq!(
        parse_connect_target("[::1]:8443"),
        Some(("::1".into(), 8443))
    );
    for bad in [
        "http://example.test/",
        "user@example.test:443",
        "example.test",
        "example.test:443/path",
        "",
    ] {
        assert_eq!(parse_connect_target(bad), None, "{bad}");
    }
    let plain = parse_plain_target("http://example.test:8080/a?b=1").unwrap();
    assert_eq!(plain.host, "example.test");
    assert_eq!(plain.port, 8080);
    assert_eq!(plain.path_and_query, "/a?b=1");
    assert_eq!(plain.authority, "example.test:8080");
    let normalized = parse_plain_target("http://EXAMPLE.test:80/project/../report?q=1").unwrap();
    assert_eq!(normalized.absolute, "http://example.test/report?q=1");
    assert_eq!(normalized.authority, "example.test");
    assert_eq!(normalized.path_and_query, "/report?q=1");
    assert!(parse_plain_target("https://example.test/").is_none());
    assert!(parse_plain_target("http://user:pass@example.test/").is_none());
    assert!(parse_plain_target("/relative").is_none());

    assert!(is_reserved_target("http", "tauri.localhost", 80));
    assert!(is_reserved_target("https", "ipc.localhost", 443));
    assert!(is_reserved_target("http", "localhost", 1980));
    assert!(is_reserved_target("https", "169.254.169.254", 443));
    assert!(!is_reserved_target("http", "localhost", 3000));
    assert!(!is_reserved_target("https", "example.test", 443));

    let token = ProxyToken::generate();
    assert_eq!(token.username.len(), 32);
    assert_eq!(token.password.len(), 32);
    assert!(token.matches_basic(&basic(&token.username, &token.password)));
    assert!(!token.matches_basic(&basic(&token.username, "wrong")));
    assert!(!token.matches_basic("Bearer abc"));
    assert!(!token.matches_basic("Basic !!!"));
    assert!(!token.matches_basic(""));
    assert_ne!(token.username, ProxyToken::generate().username);
}

#[test]
fn blocked_forwarder_accepts_and_closes_without_forwarding() {
    let blocker = BlockedForwarder::start().unwrap();
    assert!(blocker.addr().ip().is_loopback());
    assert_eq!(blocker.url(), format!("http://{}", blocker.addr()));
    for request in [
        "CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\n\r\n",
        "GET http://example.test/a HTTP/1.1\r\nHost: example.test\r\n\r\n",
    ] {
        let mut stream = TcpStream::connect(blocker.addr()).expect("connect blocker");
        stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut buffer = [0u8; 64];
        match stream.read(&mut buffer) {
            Ok(0) => {}
            // Closing a socket with unread request bytes may surface as a
            // reset on Linux; either way no proxy response is returned.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::ConnectionAborted
                ) => {}
            other => panic!("blocker must close without a proxy response: {other:?}"),
        }
    }
}
