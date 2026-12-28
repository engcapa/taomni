//! macOS loopback preview route: Host/token/GET/traversal validation and
//! revocation through the shared listener (migrated HTML assertions).
use super::{Fixture, OWNER};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn http_request(port: u16, raw: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(raw.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn loopback_serves_active_tokens_and_rejects_bad_host_method_and_traversal() {
    crate::viewer::local_html::protocol::ensure_registered(
        crate::browser::local::lookup_token,
        crate::browser::local::shutdown,
    );
    let origin = crate::viewer::loopback::origin().to_string();
    let host = crate::viewer::loopback::host_header().to_string();
    let port = crate::viewer::loopback::port();
    assert_eq!(origin, format!("http://127.0.0.1:{port}"));

    let fixture = Fixture::new();
    let path = fixture.html(
        "index.html",
        "<h1>loopback ok</h1><link href='assets/app.css'>",
    );
    fixture.write("assets/app.css", "h1{color:green}");
    let session = fixture.open_local("loopback-test", &path);
    let token = session.preview.token.clone();

    let ok = http_request(
        port,
        &format!("GET /{token}/index.html HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    );
    assert!(ok.starts_with("HTTP/1.1 200 OK"), "{ok}");
    assert!(ok.contains("sandbox allow-scripts"), "{ok}");
    assert!(ok.contains("taomni-html-preview"), "{ok}");
    assert!(
        ok.to_ascii_lowercase().contains("cache-control: no-store"),
        "{ok}"
    );

    let asset = http_request(
        port,
        &format!(
            "GET /{token}/assets/app.css HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(asset.starts_with("HTTP/1.1 200 OK"), "{asset}");
    assert!(asset.contains("text/css"), "{asset}");
    assert!(asset.contains("h1{color:green}"), "{asset}");

    let wrong_host = http_request(
        port,
        &format!(
            "GET /{token}/index.html HTTP/1.1\r\nHost: evil.example:{port}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(wrong_host.starts_with("HTTP/1.1 403"), "{wrong_host}");

    let bad_token = http_request(
        port,
        &format!(
            "GET /{}/index.html HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n",
            "0".repeat(32)
        ),
    );
    assert!(bad_token.starts_with("HTTP/1.1 403"), "{bad_token}");

    let post = http_request(
        port,
        &format!(
            "POST /{token}/index.html HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(post.starts_with("HTTP/1.1 405"), "{post}");

    let traversal = http_request(
        port,
        &format!(
            "GET /{token}/%2e%2e/secret HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(traversal.starts_with("HTTP/1.1 403"), "{traversal}");

    // The token root itself is constrained to the preview table.
    let origin_probe = http_request(
        port,
        &format!("GET /_net/AAAA HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    );
    assert!(origin_probe.starts_with("HTTP/1.1 403"), "{origin_probe}");

    // Closing the tab revokes the token for loopback requests immediately.
    fixture.service.close_tab("loopback-test", OWNER).unwrap();
    let revoked = http_request(
        port,
        &format!("GET /{token}/index.html HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    );
    assert!(revoked.starts_with("HTTP/1.1 403"), "{revoked}");

    // A temp copy is served over loopback too but only the file itself.
    let temp = crate::viewer::create_temp("loop.html", b"<p>loop temp</p>").unwrap();
    let dir = std::path::Path::new(&temp.path).parent().unwrap();
    fs::write(dir.join("sibling.txt"), b"no").unwrap();
    let temp_session = fixture.open_as(
        "temp-loop",
        std::path::Path::new(&temp.path),
        OWNER,
        super::GENERATION,
        "remote-temp",
        false,
        true,
        "app",
        None,
    );
    let temp_token = temp_session.preview.token.clone();
    let ok_temp = http_request(
        port,
        &format!(
            "GET /{temp_token}/loop.html HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(ok_temp.starts_with("HTTP/1.1 200 OK"), "{ok_temp}");
    let sibling = http_request(
        port,
        &format!(
            "GET /{temp_token}/sibling.txt HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(sibling.starts_with("HTTP/1.1 403"), "{sibling}");
    fixture.service.close_tab("temp-loop", OWNER).unwrap();
    crate::viewer::release_temp(&temp.path).unwrap();
}
