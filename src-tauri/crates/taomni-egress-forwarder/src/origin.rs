//! Optional single-origin HTTP policy for controlled native browsing.
//! Chromium services can issue requests outside a page's request handler.
use super::{ForwardError, forward, proxy_failed};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct HttpOrigin {
    host: String,
    port: u16,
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
            denied: AtomicBool::new(false),
        })
    }

    pub(super) fn admits(&self, method: &str, raw: &str) -> bool {
        let valid = method == "GET"
            && forward::parse_plain_target(raw)
                .is_some_and(|r| r.host == self.host && r.port == self.port);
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
