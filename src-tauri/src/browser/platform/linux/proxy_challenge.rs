//! A synthetic proxy challenge may receive the per-listener credential only
//! for the exact live socket. Never resolve a hostname on the auth path.
use std::net::{IpAddr, SocketAddr};

pub(super) fn matches_listener(expected: SocketAddr, host: Option<&str>, port: u32) -> bool {
    expected.ip().is_loopback()
        && Some(expected.ip()) == host.and_then(|h| h.parse::<IpAddr>().ok())
        && u32::from(expected.port()) == port
        && port != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_owned_loopback_address_and_current_port_match_without_resolution() {
        let current: SocketAddr = "127.0.0.1:18081".parse().unwrap();
        assert!(matches_listener(current, Some("127.0.0.1"), 18081));
        for (host, port) in [
            (Some("127.0.0.1"), 18080),
            (Some("127.0.0.2"), 18081),
            (Some("localhost"), 18081),
            (Some("::1"), 18081),
            (Some("192.0.2.1"), 18081),
            (Some("127.0.0.1"), 0),
            (None, 18081),
            (Some("127.0.0.1"), u32::MAX),
        ] {
            assert!(!matches_listener(current, host, port))
        }
        assert!(!matches_listener(
            "192.0.2.1:18081".parse().unwrap(),
            Some("192.0.2.1"),
            18081
        ));
    }
}
