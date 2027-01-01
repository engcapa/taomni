use super::{LOOPBACK_DOCUMENT, LocalProxyForwarder, Route, basic_header};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

#[test]
fn virtual_host_has_no_unpinned_route_or_reserved_loopback_alias() {
    for raw in [
        "http://document.taomni.test/",
        "http://document.taomni.test:443/",
        "http://document.taomni.test:1980/",
        "http://document.taomni.test.:39181/",
        "http://user@document.taomni.test:39181/",
        "https://document.taomni.test:39181/",
        "http://document.taomni.test:39181@other.test/",
        "http://127.0.0.1:39181/",
        "http://localhost:39181/",
    ] {
        assert!(
            LocalProxyForwarder::for_loopback_http_get(&Route::Direct, &raw.parse().unwrap())
                .is_err()
        );
    }
    let origin = "http://document.taomni.test:39181/".parse().unwrap();
    let proxy = Route::Proxy {
        kind: "http",
        host: "127.0.0.1",
        port: 39182,
        username: "",
        password: "",
    };
    assert!(LocalProxyForwarder::for_loopback_http_get(&proxy, &origin).is_err());
    assert!(LocalProxyForwarder::for_http_get(&Route::Direct, &origin).is_err());
}

fn read_head(stream: &mut TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        assert!(bytes.len() <= 8192);
    }
    String::from_utf8(bytes).unwrap()
}

fn accept(origin: &TcpListener) -> TcpStream {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        match origin.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                return stream;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("local HTTP listener: {e}"),
        }
    }
}

#[test]
fn only_authenticated_get_can_reach_the_fixed_socket_and_credentials_stay_local() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    origin.set_nonblocking(true).unwrap();
    other.set_nonblocking(true).unwrap();
    let host = format!(
        "{LOOPBACK_DOCUMENT}:{}",
        origin.local_addr().unwrap().port()
    );
    let url = format!("http://{host}/one#anchor").parse().unwrap();
    let relay = LocalProxyForwarder::for_loopback_http_get(&Route::Direct, &url).unwrap();
    let token = basic_header(&relay.token().username, &relay.token().password);
    let request = |line: &str, authorization: &str, headers: &str| {
        let mut browser = TcpStream::connect(relay.addr()).unwrap();
        write!(browser, "{line} HTTP/1.1\r\nHost: {host}\r\nProxy-Authorization: {authorization}\r\n{headers}\r\n").unwrap();
        browser
    };
    let get = format!("GET http://{host}/second?q=two%20words");
    let mut denied = request(&get, "Basic wrong", "");
    assert!(read_head(&mut denied).starts_with("HTTP/1.1 407 "));
    assert_eq!(origin.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    assert!(!relay.denied_origin());
    let mut browser = request(&get, &token, "");
    let mut server = accept(&origin);
    let sent = read_head(&mut server).to_ascii_lowercase();
    assert!(sent.starts_with("get /second?q=two%20words http/1.1\r\n"));
    assert!(sent.contains(&format!("\r\nhost: {host}\r\n")));
    assert!(!sent.contains("proxy-authorization"));
    assert!(!sent.contains(&token.to_ascii_lowercase()));
    server
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
        .unwrap();
    assert!(read_head(&mut browser).starts_with("HTTP/1.1 200 "));
    let mut bytes = [0; 2];
    browser.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"ok");
    let port = other.local_addr().unwrap().port();
    for (line, extra) in [
        (format!("GET http://{LOOPBACK_DOCUMENT}:{port}/"), ""),
        (format!("GET http://{host}@other.test/"), ""),
        (format!("POST http://{host}/"), ""),
        (format!("CONNECT {host}"), ""),
        (get, "Connection: Upgrade\r\nUpGrAdE: websocket\r\n"),
    ] {
        let mut browser = request(&line, &token, extra);
        assert!(read_head(&mut browser).starts_with("HTTP/1.1 403 "));
    }
    assert!(relay.denied_origin());
    for listener in [&origin, &other] {
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }
    let address = relay.addr();
    drop(relay);
    assert!(TcpStream::connect(address).is_err());
}
