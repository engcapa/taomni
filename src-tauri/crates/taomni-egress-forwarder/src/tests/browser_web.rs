//! Exercise the actual listener with a disposable origin and failing proxy.
//! None of these tests require a public resolver or a live Internet site.
use super::*;
use std::net::TcpListener;

fn request(forwarder: &LocalProxyForwarder, host: &str, tunnel: bool) -> String {
    let mut stream = connect_blocking(forwarder.addr());
    let target = if tunnel {
        format!("CONNECT {host}")
    } else {
        format!("GET http://{host}/one?q=two")
    };
    write!(
        stream,
        "{target} HTTP/1.1\r\nHost: {host}\r\nProxy-Authorization: {}\r\n\r\n",
        token_header(forwarder)
    )
    .unwrap();
    read_head_blocking(&mut stream).0
}

#[test]
fn ordinary_loopback_is_authenticated_controlled_and_keeps_the_document_authority() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("studio.localhost:{}", listener.local_addr().unwrap().port());
    let browser = LocalProxyForwarder::for_browser_web(&Route::Direct).unwrap();
    let public = LocalProxyForwarder::for_public_web(&Route::Direct).unwrap();
    let mut unauthorized = connect_blocking(browser.addr());
    write!(
        unauthorized,
        "GET http://{host}/ HTTP/1.1\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    assert_eq!(status_code(&read_head_blocking(&mut unauthorized).0), "407");
    for tunnel in [false, true] {
        assert_eq!(status_code(&request(&public, &host, tunnel)), "403");
        for reserved in [
            "127.0.0.1:1980",
            "tauri.localhost:8123",
            "169.254.169.254:80",
            "localhost:22",
        ] {
            assert_eq!(
                status_code(&request(&browser, reserved, tunnel)),
                "403",
                "{reserved}"
            );
        }
    }
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    listener.set_nonblocking(false).unwrap();
    let origin = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (head, _) = read_head_blocking(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
        head
    });
    assert_eq!(status_code(&request(&browser, &host, false)), "200");
    let forwarded = origin.join().unwrap();
    assert!(forwarded.starts_with("GET /one?q=two HTTP/1.1"));
    assert!(forwarded.contains(&format!("Host: {host}\r\n")));
    assert!(
        !forwarded
            .to_ascii_lowercase()
            .contains("proxy-authorization")
    );
    assert!(!forwarded.contains(&token_header(&browser)));
}

#[test]
fn fixed_http_failure_does_not_bypass_even_for_a_numeric_loopback_target() {
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let destination = trap.local_addr().unwrap().to_string();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = proxy.local_addr().unwrap().port();
    let browser =
        LocalProxyForwarder::for_browser_web(&route("http", "127.0.0.1", port, "", "")).unwrap();
    let upstream = std::thread::spawn(move || {
        let mut observed = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = proxy.accept().unwrap();
            observed.push(read_head_blocking(&mut stream).0);
            stream
                .write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        }
        observed
    });
    for tunnel in [false, true] {
        assert_eq!(status_code(&request(&browser, &destination, tunnel)), "502");
    }
    let observed = upstream.join().unwrap();
    assert!(observed[0].starts_with(&format!("GET http://{destination}/one?q=two ")));
    assert!(observed[1].starts_with(&format!("CONNECT {destination} ")));
    assert!(
        !observed
            .iter()
            .any(|head| head.contains(&token_header(&browser)))
    );
    drop(browser);
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
