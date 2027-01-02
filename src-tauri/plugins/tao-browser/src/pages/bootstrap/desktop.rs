//! Endpoint veto for sandboxed desktop network helpers. The signed CEF
//! request context owns routing. A process sample can invalidate a route,
//! but never grants one or proves that a particular protocol was used.
use super::{Route, refused};
use std::{io, net::SocketAddr};
use taomni_browser_routing::browser_web;

#[derive(Debug)]
pub(in crate::pages) struct DesktopRoute {
    route: Route,
    controls: Vec<u16>,
}

impl DesktopRoute {
    pub fn new(route: Route) -> io::Result<Self> {
        let controls = browser_web::reserved_loopback_ports();
        if let Some(peer) = route.endpoint() {
            let ip = peer.ip().to_canonical();
            if ip != peer.ip()
                || browser_web::reserved_ip(ip)
                || peer.port() == 0
                || ip.is_loopback() && controls.contains(&peer.port())
                || matches!(route, Route::AuthenticatedRelay(0..=1023))
            {
                return Err(refused());
            }
        }
        Ok(Self { route, controls })
    }

    pub fn endpoint(&self) -> Option<SocketAddr> {
        self.route.endpoint()
    }

    pub fn verify(&self) -> io::Result<()> {
        // The process launch and each census must agree on the controller
        // set. Neither sample is a substitute for context verification.
        (self.controls == browser_web::reserved_loopback_ports())
            .then_some(())
            .ok_or_else(refused)
    }

    pub fn tcp(&self, peer: SocketAddr) -> bool {
        let peer = SocketAddr::new(peer.ip().to_canonical(), peer.port());
        match self.endpoint() {
            Some(server) => peer == server,
            None => browser_web::peer(peer, &self.controls),
        }
    }

    pub fn udp(&self, peer: SocketAddr) -> bool {
        // A fixed *web* proxy cannot stand in for a TURN server. A UDP
        // peer alone does not identify ICE, TURN, DTLS or QUIC.
        browser_web::peer(peer, &self.controls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taomni_browser_routing::portable::ProxyKind;

    #[test]
    fn only_direct_or_the_pinned_server_can_carry_web_tcp() {
        let peer = |address: &str| address.parse::<SocketAddr>().unwrap();
        let direct = DesktopRoute::new(Route::NativeDirect).unwrap();
        direct.verify().unwrap();
        let relay = DesktopRoute::new(Route::AuthenticatedRelay(35719)).unwrap();
        let proxy =
            DesktopRoute::new(Route::NativeProxy(ProxyKind::Socks5, peer("[::1]:1080"))).unwrap();
        for raw in [
            "127.0.0.1:8080",
            "[::1]:8080",
            "10.10.0.5:3000",
            "8.8.8.8:443",
            "[fc00::2]:443",
            "[2001:4860:4860::8888]:443",
        ] {
            let address = peer(raw);
            assert!(direct.tcp(address) && direct.udp(address), "{raw}");
            assert!(!proxy.tcp(address) && !relay.tcp(address), "{raw}");
        }
        for raw in [
            "[::ffff:7f00:1]:1980",
            "[::1]:1980",
            "127.0.0.2:1980",
            "169.254.169.254:80",
            "8.8.8.8:22",
            "[::]:443",
        ] {
            let address = peer(raw);
            assert!(!direct.tcp(address) && !proxy.udp(address), "{raw}");
        }
        assert!(relay.tcp(peer("[::ffff:7f00:1]:35719")));
        assert!(!relay.tcp(peer("127.0.0.2:35719")));
        assert!(proxy.tcp(peer("[::1]:1080")));
        assert!(!proxy.tcp(peer("127.0.0.1:1080")));
        assert!(DesktopRoute::new(Route::AuthenticatedRelay(1980)).is_err());
        assert!(DesktopRoute::new(Route::AuthenticatedRelay(443)).is_err());
        assert!(
            DesktopRoute::new(Route::NativeProxy(
                ProxyKind::Http,
                peer("169.254.169.254:8080")
            ))
            .is_err()
        );
    }
}
