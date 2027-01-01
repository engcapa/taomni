use super::*;
use std::convert::Infallible;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};

async fn headers(io: &mut BufReader<DuplexStream>) -> String {
    let mut all = String::new();
    loop {
        let mut l = String::new();
        let n = io.read_line(&mut l).await.unwrap();
        if n == 0 || l == "\r\n" {
            break;
        }
        all.push_str(&l)
    }
    all
}
fn admitted(method: &str, submitted: &str, dest: &str, auth: Option<&str>) -> Admitted {
    Admitted {
        method: method.into(),
        submitted_target: submitted.into(),
        canonical_destination: dest.into(),
        canonical_authority: "example.test".into(),
        upstream_proxy_auth: auth.map(str::to_owned),
    }
}
#[test]
fn validates_admission_metadata_and_does_not_consume_body_bytes() {
    let head=b"POST http://example.test/a HTTP/1.1\r\nHost: example.test\r\nContent-Length: 3\r\nProxy-Authorization: Basic fixture\r\n\r\n";
    let p = read_admission(head).unwrap();
    assert_eq!(p.method, "POST");
    assert_eq!(p.target, "http://example.test/a");
    assert_eq!(p.proxy_authorization.as_deref(), Some("Basic fixture"));
    assert!(read_admission(&head[..head.len() - 1]).is_none());
    assert!(read_admission(&[head.as_slice(), b"one"].concat()).is_none());
}
#[tokio::test]
async fn normal_post_is_framed_on_both_sides_and_authority_is_rebuilt() {
    let raw = "http://EXAMPLE.TEST:80/project/../a";
    let prefix = format!(
        "POST {raw} HTTP/1.1\r\nHost: EXAMPLE.TEST:80\r\nContent-Length: 4\r\nProxy-Authorization: Basic local-fixture\r\nX-Page: retain\r\n\r\nbody"
    );
    let (mut user, client) = tokio::io::duplex(4096);
    let (upstream, peer) = tokio::io::duplex(4096);
    let proxy = exchange(
        client,
        upstream,
        prefix.into_bytes(),
        admitted(
            "POST",
            raw,
            "http://example.test/a",
            Some("Basic remote-fixture"),
        ),
        Arc::new(|| {}),
    );
    let service = async move {
        let mut peer = BufReader::new(peer);
        let h = headers(&mut peer).await;
        assert!(h.starts_with("POST http://example.test/a HTTP/1.1"));
        assert!(h.contains("Host: example.test\r\n"));
        assert!(h.contains("X-Page: retain"));
        assert!(!h.contains("local-fixture"));
        assert!(h.contains("Proxy-Authorization: Basic remote-fixture"));
        let mut body = [0; 4];
        peer.read_exact(&mut body).await.unwrap();
        assert_eq!(&body, b"body");
        peer.get_mut()
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
            .await
            .unwrap();
    };
    let read = async move {
        let mut b = Vec::new();
        user.read_to_end(&mut b).await.unwrap();
        assert!(b.ends_with(b"\r\nOK"));
    };
    let (a, (), ()) = tokio::join!(proxy, service, read);
    a.unwrap();
}
#[tokio::test]
async fn upstream_proxy_challenge_is_not_exposed_as_a_site_prompt() {
    let raw = "http://example.test/a";
    let (mut user, client) = tokio::io::duplex(4096);
    let (upstream, s) = tokio::io::duplex(4096);
    let proxy = exchange(
        client,
        upstream,
        format!("GET {raw} HTTP/1.1\r\nHost: example.test\r\n\r\n").into_bytes(),
        admitted("GET", raw, "/a", None),
        Arc::new(|| {}),
    );
    let service = async move {
        let mut s = BufReader::new(s);
        let h = headers(&mut s).await;
        assert!(h.starts_with("GET /a "));
        assert!(!h.to_lowercase().contains("proxy-authorization"));
        s.get_mut().write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"owned\"\r\nContent-Length: 0\r\n\r\n").await.unwrap();
    };
    let read = async move {
        let mut b = String::new();
        user.read_to_string(&mut b).await.unwrap();
        assert!(
            b.is_empty(),
            "a rejected route must send zero site response bytes"
        );
        assert!(!b.contains("Proxy-Authenticate") && !b.contains("owned"));
    };
    let (r, (), ()) = tokio::join!(proxy, service, read);
    assert!(
        r.is_err(),
        "native transport must fail instead of committing a fake site error"
    );
}

#[tokio::test]
async fn actual_upstream_http_error_is_preserved_over_the_production_tcp_adapter() {
    use tokio::net::{TcpListener, TcpStream};
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = TcpStream::connect(local.local_addr().unwrap())
        .await
        .unwrap();
    let relay = local.accept().await.unwrap().0;
    let upstream = TcpStream::connect(origin.local_addr().unwrap())
        .await
        .unwrap();
    let peer = origin.accept().await.unwrap().0;
    let spec = Admitted {
        method: "GET".into(),
        submitted_target: "/a".into(),
        canonical_destination: "/a".into(),
        canonical_authority: "example.test".into(),
        upstream_proxy_auth: None,
    };
    let proxy = exchange_tcp(
        relay,
        upstream,
        b"GET /a HTTP/1.1\r\nHost: example.test\r\n\r\n".to_vec(),
        spec,
        Arc::new(|| {}),
    );
    let serve = async move {
        let mut peer = BufReader::new(peer);
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        assert_eq!(line, "GET /a HTTP/1.1\r\n");
        loop {
            line.clear();
            assert_ne!(peer.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
        }
        peer.get_mut()
            .write_all(
                b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 6\r\nConnection: close\r\n\r\norigin",
            )
            .await
            .unwrap();
    };
    let read = async move {
        let mut wire = String::new();
        client.read_to_string(&mut wire).await.unwrap();
        assert!(wire.starts_with("HTTP/1.1 502") && wire.ends_with("origin"));
    };
    let (result, _, _) = tokio::join!(proxy, serve, read);
    result.unwrap();
}

#[tokio::test]
async fn a_regular_chunked_upload_is_delimited_and_has_one_response_owner() {
    let raw = "http://example.test/form";
    let prefix = format!(
        "POST {raw} HTTP/1.1\r\nHost: example.test\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"
    );
    let (mut user, client) = tokio::io::duplex(8192);
    let (upstream, s) = tokio::io::duplex(8192);
    let proxy = exchange(
        client,
        upstream,
        prefix.into_bytes(),
        admitted("POST", raw, "/form", None),
        Arc::new(|| {}),
    );
    let observed = Arc::new(Mutex::new(Vec::<u8>::new()));
    let got = observed.clone();
    let service = async move {
        let local_server = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(
                TokioIo::new(s),
                service_fn(move |req: Request<Incoming>| {
                    let observed = observed.clone();
                    async move {
                        assert_eq!(req.uri(), "/form");
                        let b = req.into_body().collect().await.unwrap().to_bytes();
                        observed.lock().unwrap().extend_from_slice(&b);
                        Ok::<_, Infallible>(empty(StatusCode::CREATED))
                    }
                }),
            );
        local_server.await.unwrap();
    };
    let read = async move {
        let mut b = String::new();
        user.read_to_string(&mut b).await.unwrap();
        assert!(b.contains("201 Created"));
        assert!(b.to_lowercase().contains("connection: close"));
    };
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let (r, (), ()) = tokio::join!(proxy, service, read);
        r.unwrap()
    })
    .await
    .unwrap();
    assert_eq!(&*got.lock().unwrap(), b"abcde");
}
#[tokio::test]
async fn websocket_switch_waits_for_the_actual_peer_and_preserves_buffered_frames() {
    let raw = "http://example.test/ws";
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let prefix = format!(
        "GET {raw} HTTP/1.1\r\nHost: example.test\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\r\n"
    );
    let (user, client) = tokio::io::duplex(8192);
    let (upstream, s) = tokio::io::duplex(8192);
    let proxy = exchange(
        client,
        upstream,
        prefix.into_bytes(),
        admitted("GET", raw, "/ws", None),
        Arc::new(|| {}),
    );
    let service = async move {
        let mut p = BufReader::new(s);
        let h = headers(&mut p).await;
        assert!(h.starts_with("GET /ws HTTP/1.1"));
        let reply = format!(
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        p.get_mut().write_all(reply.as_bytes()).await.unwrap();
        // A normal unmasked server text frame, followed by a normal masked
        // client text frame. No new HTTP authorization exists inside a switch.
        p.get_mut().write_all(&[0x81, 1, b'a']).await.unwrap();
        let mut frame = [0; 7];
        p.read_exact(&mut frame).await.unwrap();
        assert_eq!(frame, [0x81, 0x81, 1, 2, 3, 4, b'b' ^ 1]);
    };
    let read = async move {
        let mut p = BufReader::new(user);
        let h = headers(&mut p).await;
        assert!(h.starts_with("HTTP/1.1 101"));
        let mut frame = [0; 3];
        p.read_exact(&mut frame).await.unwrap();
        assert_eq!(frame, [0x81, 1, b'a']);
        p.get_mut()
            .write_all(&[0x81, 0x81, 1, 2, 3, 4, b'b' ^ 1])
            .await
            .unwrap();
        p.get_mut().shutdown().await.unwrap();
    };
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        let (r, (), ()) = tokio::join!(proxy, service, read);
        r.unwrap()
    })
    .await
    .unwrap();
}

#[test]
fn trailers_keep_normal_end_metadata_without_reintroducing_hop_state() {
    let mut h = HeaderMap::new();
    h.insert("x-transfer-receipt", HeaderValue::from_static("complete"));
    h.insert(header::CONNECTION, HeaderValue::from_static("x-transient"));
    h.insert("x-transient", HeaderValue::from_static("hop"));
    h.insert(
        header::PROXY_AUTHORIZATION,
        HeaderValue::from_static("fixture"),
    );
    h.insert(header::HOST, HeaderValue::from_static("example.test"));
    clean_trailers(&mut h);
    assert_eq!(h.len(), 1);
    assert_eq!(h.get("x-transfer-receipt").unwrap(), "complete");
}
