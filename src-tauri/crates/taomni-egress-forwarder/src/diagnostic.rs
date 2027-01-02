//! The diagnostic CEF process cannot hold an ordinary proxy credential.
//! The signed supervisor may prove ownership of an individual TCP connection
//! and present a fresh in-memory token on its behalf. A wire header, even
//! one with the right value, can never select this authentication method.
#[cfg(any(test, target_os = "macos"))]
use super::{
    ForwardError, LocalProxyForwarder, Peer, Route, UpstreamProxy, WebPolicy, proxy_failed,
};
use super::{ProxyToken, SocketAddr};

pub(super) type PeerProof =
    Box<dyn Fn(SocketAddr, SocketAddr) -> Option<ProxyToken> + Send + Sync + 'static>;

pub(super) struct Authentication {
    pub(super) token: ProxyToken,
    pub(super) peer: Option<PeerProof>,
}

impl Authentication {
    pub(super) fn permits(&self, wire: Option<&str>, client: &tokio::net::TcpStream) -> bool {
        let Some(proof) = self.peer.as_deref() else {
            return wire.is_some_and(|value| self.token.matches_basic(value));
        };
        if wire.is_some() {
            return false;
        }
        let (Ok(ours), Ok(theirs)) = (client.local_addr(), client.peer_addr()) else {
            return false;
        };
        let loopback = std::net::Ipv4Addr::LOCALHOST;
        if ours.ip() != loopback || theirs.ip() != loopback || ours == theirs {
            return false;
        }
        proof(ours, theirs).is_some_and(|p| {
            p.realm == self.token.realm
                && p.username == self.token.username
                && p.password == self.token.password
        })
    }
}

#[cfg(any(test, target_os = "macos"))]
impl LocalProxyForwarder {
    /// Bind an isolated, public-destination-only route without proxy secrets.
    /// The supervisor supplies its own listener token for each *verified*
    /// connection. It must authenticate the socket owner before doing so.
    pub fn for_diagnostic_web(
        route: &Route<'_>,
        peer: impl Fn(SocketAddr, SocketAddr) -> Option<ProxyToken> + Send + Sync + 'static,
    ) -> Result<Self, ForwardError> {
        let policy = WebPolicy::PublicProbe;
        let upstream = match UpstreamProxy::from_route(route)? {
            Some(proxy) if proxy.has_credentials() => {
                return Err(proxy_failed("diagnostic-credentials"));
            }
            Some(proxy) => Peer::WebProxy(proxy, policy),
            None => Peer::WebDirect(policy),
        };
        Self::listen_bound(upstream, None, Some(Box::new(peer)))
    }
}
