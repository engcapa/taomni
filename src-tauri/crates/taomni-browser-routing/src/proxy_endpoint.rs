//! An upstream endpoint is an address, never a URL carrying user information.
use std::net::{IpAddr, Ipv6Addr};
use url::Host;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyKind {
    Http,
    Socks5,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    pub fn parse(scheme: &str, raw: &str, port: u16) -> Result<Self, &'static str> {
        let kind = match scheme {
            "http" => ProxyKind::Http,
            "socks5" => ProxyKind::Socks5,
            _ => return Err("proxy-kind"),
        };
        let raw = raw.trim();
        if raw.is_empty()
            || port == 0
            || raw.chars().any(|c| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(c, '/' | '\\' | '?' | '#' | '@' | '%')
            })
        {
            return Err("proxy-endpoint");
        }
        let host = if let Ok(ip) = raw.parse::<IpAddr>() {
            ip.to_string()
        } else {
            match Host::parse(raw).map_err(|_| "proxy-endpoint")? {
                Host::Ipv6(ip) => ip.to_string(),
                Host::Ipv4(ip) => ip.to_string(),
                Host::Domain(name) if !name.is_empty() => name,
                _ => return Err("proxy-endpoint"),
            }
        };
        Ok(Self { kind, host, port })
    }
    pub fn url(&self) -> String {
        let scheme = match self.kind {
            ProxyKind::Http => "http",
            ProxyKind::Socks5 => "socks5",
        };
        let host = if self.host.parse::<Ipv6Addr>().is_ok() {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{scheme}://{host}:{}", self.port)
    }

    /// Basic user IDs cannot contain a colon; RFC 1929 lengths are in octets.
    /// Never truncate, substitute another principal or return input in diagnostics.
    pub fn authenticated(&self, user: &str, password: &str) -> Result<bool, &'static str> {
        if user.is_empty() && password.is_empty() {
            return Ok(false);
        }
        if user.chars().chain(password.chars()).any(char::is_control)
            || match self.kind {
                ProxyKind::Http => user.contains(':'),
                ProxyKind::Socks5 => {
                    !(1..=255).contains(&user.len()) || !(1..=255).contains(&password.len())
                }
            }
        {
            return Err("proxy-auth");
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_http_port_and_ipv6_are_preserved_without_a_credential_url() {
        for address in ["::1", "[::1]"] {
            let e = Endpoint::parse("http", address, 80).unwrap();
            assert_eq!(e.host, "::1");
            assert_eq!(e.url(), "http://[::1]:80");
        }
        let e = Endpoint::parse("socks5", "EXAMPLE.test", 1080).unwrap();
        assert_eq!(e.url(), "socks5://example.test:1080");
        for (kind, host, port) in [
            ("ftp", "example.test", 1),
            ("http", "example.test", 0),
            ("http", "user@example.test", 80),
            ("http", "example.test/path", 80),
            ("http", "example.test:81", 80),
        ] {
            assert!(Endpoint::parse(kind, host, port).is_err());
        }
    }
    #[test]
    fn optional_credentials_are_validated_without_echoing_or_downgrading_them() {
        let http = Endpoint::parse("http", "example.test", 80).unwrap();
        let socks = Endpoint::parse("socks5", "example.test", 1080).unwrap();
        assert_eq!(http.authenticated("", ""), Ok(false));
        assert_eq!(http.authenticated("fixture", "test:only"), Ok(true));
        assert_eq!(
            http.authenticated("fixture:other", "test"),
            Err("proxy-auth")
        );
        for pair in [("fixture", "test\0only"), ("fixture\n", "inert")] {
            assert_eq!(http.authenticated(pair.0, pair.1), Err("proxy-auth"));
        }
        assert_eq!(socks.authenticated("test", &"x".repeat(255)), Ok(true));
        assert_eq!(
            socks.authenticated("test", &"é".repeat(128)),
            Err("proxy-auth")
        );
        assert_eq!(socks.authenticated("", "test"), Err("proxy-auth"));
    }
}
