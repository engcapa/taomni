//! Real loopback sockets exercise the separate supervisor proof. No public
//! connection or DNS lookup is used. The mock upstream always fails closed.
use super::*;
use std::net::TcpListener;

fn ask(proxy: &LocalProxyForwarder, target: &str, header: &str) -> String {
    let mut stream = connect_blocking(proxy.addr());
    write!(
        stream,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{header}\r\n"
    )
    .unwrap();
    read_head_blocking(&mut stream).0
}

#[test]
fn no_auth_or_wrong_owner_never_authorizes_a_diagnostic_connection() {
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = trap.local_addr().unwrap().port();
    let fixed = route("http", "127.0.0.1", port, "", "");
    let address = "www.example.org:443";
    let expected = Arc::new(Mutex::new(None::<(SocketAddr, ProxyToken)>));
    let owner = expected.clone();
    let proxy = LocalProxyForwarder::for_diagnostic_web(&fixed, move |local, remote| {
        let guard = owner.lock().unwrap();
        let (addr, token) = guard.as_ref()?;
        (local == *addr && remote.port() > 0).then(|| token.clone())
    })
    .unwrap();
    trap.set_nonblocking(true).unwrap();
    assert_eq!(status_code(&ask(&proxy, address, "")), "403");
    *expected.lock().unwrap() = Some((proxy.addr(), ProxyToken::generate()));
    assert_eq!(status_code(&ask(&proxy, address, "")), "403");
    *expected.lock().unwrap() = Some((proxy.addr(), proxy.token().clone()));
    let wire = format!("Proxy-Authorization: {}\r\n", token_header(&proxy));
    assert_eq!(status_code(&ask(&proxy, address, &wire)), "403");
    for forbidden in ["localhost:3210", "127.0.0.1:1980", "169.254.169.254:443"] {
        assert_eq!(status_code(&ask(&proxy, forbidden, "")), "403");
    }
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );

    trap.set_nonblocking(false).unwrap();
    let upstream = std::thread::spawn(move || {
        let (mut stream, _) = trap.accept().unwrap();
        let request = read_head_blocking(&mut stream).0;
        stream
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        request
    });
    assert_eq!(status_code(&ask(&proxy, address, "")), "502");
    let observed = upstream.join().unwrap();
    assert!(observed.starts_with("CONNECT www.example.org:443 "));
    assert!(
        !observed
            .to_ascii_lowercase()
            .contains("proxy-authorization")
    );
    assert!(!observed.contains(&proxy.token().username));
    *expected.lock().unwrap() = None;
    assert_eq!(status_code(&ask(&proxy, address, "")), "403");
}

#[test]
fn no_saved_proxy_credentials_can_be_used_by_a_diagnostic_launch() {
    for scheme in ["http", "socks5"] {
        let saved = route(scheme, "127.0.0.1", 40404, "remembered", "secret");
        assert!(LocalProxyForwarder::for_diagnostic_web(&saved, |_, _| None).is_err());
    }
}
