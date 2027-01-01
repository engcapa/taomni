//! Optional single-origin HTTP policy for controlled native browsing.
//! Chromium services can issue requests outside a page's request handler.
use super::{ForwardError, forward, proxy_failed};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct HttpOrigin {
    host: String,
    port: u16,
    tunnel: bool,
    denied: AtomicBool,
}

impl HttpOrigin {
    pub(super) fn new(url: &url::Url) -> Result<Self, ForwardError> {
        let parsed = forward::parse_plain_target(url.as_str())
            .filter(|request| !forward::is_reserved_target("http", &request.host, request.port))
            .ok_or_else(|| proxy_failed("proxy-origin"))?;
        Ok(Self {
            host: parsed.host,
            port: parsed.port,
            tunnel: false,
            denied: AtomicBool::new(false),
        })
    }

    pub(super) fn tunnel(url: &url::Url) -> Result<Self, ForwardError> {
        let host = url.host_str().ok_or_else(|| proxy_failed("proxy-origin"))?;
        let port = url
            .port_or_known_default()
            .ok_or_else(|| proxy_failed("proxy-origin"))?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || port == 0
            || super::is_reserved_address(url)
        {
            return Err(proxy_failed("proxy-origin"));
        }
        Ok(Self {
            host: host.trim_matches(['[', ']']).to_owned(),
            port,
            tunnel: true,
            denied: AtomicBool::new(false),
        })
    }

    pub(super) fn admits(&self, method: &str, raw: &str) -> bool {
        let valid = if self.tunnel {
            method == "CONNECT"
                && forward::parse_connect_target(raw)
                    .is_some_and(|(host, port)| host == self.host && port == self.port)
        } else {
            method == "GET"
                && forward::parse_plain_target(raw)
                    .is_some_and(|r| r.host == self.host && r.port == self.port)
        };
        if !valid {
            self.denied.store(true, Ordering::Release);
        }
        valid
    }

    pub(super) fn denied(&self) -> bool {
        self.denied.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LocalProxyForwarder, Route};
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    #[test]
    fn tunnel_is_exclusive_to_one_https_authority() {
        let guard = HttpOrigin::tunnel(&"https://127.0.0.1:39287/secure".parse().unwrap()).unwrap();
        assert!(guard.admits("CONNECT", "127.0.0.1:39287"));
        assert!(!guard.denied());
        for bad in [
            "127.0.0.1:443",
            "127.0.0.1:39287/",
            "other:39287",
            "user@127.0.0.1:39287",
        ] {
            assert!(!guard.admits("CONNECT", bad));
        }
        assert!(!guard.admits("GET", "http://127.0.0.1:39287/"));
        assert!(guard.denied());
        for bad in [
            "https://user@other.test",
            "http://example.org/",
            "https://tauri.localhost/",
        ] {
            assert!(HttpOrigin::tunnel(&bad.parse().unwrap()).is_err());
        }
    }
    #[test]
    fn rejects_unrelated_requests_before_any_upstream_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let route = Route::Proxy {
            kind: "http",
            host: "127.0.0.1",
            port: listener.local_addr().unwrap().port(),
            username: "",
            password: "",
        };
        let url = "http://document.taomni.test:8090/one".parse().unwrap();
        let proxy = LocalProxyForwarder::for_http_get(&route, &url).unwrap();
        assert!(!proxy.denied_origin());
        for (request, code) in [
            ("GET http://document.taomni.test:8090/two", "407"),
            ("CONNECT other.invalid:443", "403"),
            ("GET http://document.taomni.test:8091/", "403"),
            ("GET http://document.taomni.test:8090@other.invalid/", "403"),
            ("POST http://document.taomni.test:8090/two", "403"),
        ] {
            let mut s = TcpStream::connect(proxy.addr()).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            write!(
                s,
                "{request} HTTP/1.1\r\nHost: document.taomni.test:8090\r\n\r\n"
            )
            .unwrap();
            let mut line = [0; 12];
            s.read_exact(&mut line).unwrap();
            assert_eq!(&line[9..], code.as_bytes());
        }
        assert!(proxy.denied_origin());
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(HttpOrigin::new(&"https://document.taomni.test".parse().unwrap()).is_err());
    }
}
