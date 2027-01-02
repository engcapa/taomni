//! Wire contract of the private, inherited engine control channel. Its
//! receiver is native/bootstrap.h. Never deserialize a surface command here.
use super::{contexts::Context, relay::Relay};
use crate::runtime::Owner;
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    path::Path,
    time::Duration,
};
use taomni_browser_routing::{
    browser_web,
    launch::VERSION,
    portable::{Network, ProxyKind},
    proxy_challenge::RELAY_REALM_PREFIX,
    proxy_endpoint::Endpoint,
    public_web,
};
use url::Url;
use zeroize::Zeroizing;

#[cfg(any(windows, target_os = "macos", test))]
pub(super) mod desktop;

fn refused() -> io::Error {
    io::Error::other("browser-unverified-route")
}

/// The extra *restriction* is sampled once before the first engine. Only a
/// separate signed lab host in a disposable profile understands the marker.
/// An invalid marker must never select the native transport.
#[cfg(any(feature = "posix-cef-candidate", windows))]
pub(super) fn restricted_control(data: &Path) -> io::Result<bool> {
    if option_env!("TAOMNI_CEF_COMPARISON_CONTROLS") != Some("restricted-pair-v1") {
        return Ok(false);
    }
    if !data.ends_with("com.taomni.app.qa/plugins/tao-browser/data") {
        return Err(refused());
    }
    let marker = data.join(".qa-restrict-fixture");
    match marker.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Ok(info) if info.is_file() && info.len() == 0 => Ok(true),
        _ => Err(refused()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    NativeDirect,
    NativeProxy(ProxyKind, SocketAddr),
    AuthenticatedRelay(u16),
}

impl Route {
    pub fn resolve(network: &Network, relay: Option<&Relay>) -> io::Result<Self> {
        match (network, relay) {
            (Network::Direct, None) => Ok(Self::NativeDirect),
            (Network::Manual { .. }, Some(relay)) if relay.port >= 1024 && relay.current() => {
                Ok(Self::AuthenticatedRelay(relay.port))
            }
            (Network::Manual { kind, host, port }, None) => {
                let endpoint = Endpoint::parse(
                    match kind {
                        ProxyKind::Http => "http",
                        ProxyKind::Socks5 => "socks5",
                    },
                    host,
                    *port,
                )
                .map_err(|_| refused())?;
                if browser_web::reserved_name(&endpoint.host) {
                    return Err(refused());
                }
                // Only resolve the saved proxy itself, once, after review.
                // Document names are never sent to this host resolver.
                let ip = match endpoint.host.parse::<IpAddr>() {
                    Ok(ip) => ip,
                    Err(_) => {
                        let (send, receive) = std::sync::mpsc::sync_channel(1);
                        std::thread::Builder::new()
                            .name("browser-proxy-resolve".into())
                            .spawn(move || {
                                let peer = (endpoint.host.as_str(), endpoint.port)
                                    .to_socket_addrs()
                                    .ok()
                                    .and_then(|all| all.min_by_key(|s| s.is_ipv6()));
                                let _ = send.send(peer);
                            })?;
                        receive
                            .recv_timeout(Duration::from_secs(4))
                            .ok()
                            .flatten()
                            .ok_or_else(refused)?
                            .ip()
                    }
                }
                .to_canonical();
                if browser_web::reserved_ip(ip)
                    || ip.is_loopback() && browser_web::reserved_loopback_ports().contains(port)
                {
                    return Err(refused());
                }
                Ok(Self::NativeProxy(*kind, SocketAddr::new(ip, *port)))
            }
            _ => Err(refused()),
        }
    }

    pub fn endpoint(self) -> Option<SocketAddr> {
        match self {
            Self::NativeDirect => None,
            Self::NativeProxy(_, peer) => Some(peer),
            Self::AuthenticatedRelay(port) => Some((Ipv4Addr::LOCALHOST, port).into()),
        }
    }

    // A fixed Linux route translates only the approved proxy endpoint.
    // Ordinary direct sites use a separate process-scoped resolver mapping.
    pub fn guest(self) -> io::Result<Option<SocketAddr>> {
        let Some(mut peer) = self.endpoint() else {
            return Ok(None);
        };
        if cfg!(target_os = "linux") {
            if peer.ip() == Ipv4Addr::LOCALHOST {
                peer.set_ip(Ipv4Addr::new(10, 0, 2, 2).into());
            } else if peer.ip() == Ipv6Addr::LOCALHOST {
                peer.set_ip(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2).into());
            } else if peer.ip().is_loopback()
                || matches!(peer.ip(), IpAddr::V4(v) if v.octets()[..3] == [10,0,2])
                || matches!(peer.ip(), IpAddr::V6(v) if v.segments()[..4] == [0xfd00,0,0,0])
            {
                return Err(refused());
            }
        }
        Ok(Some(peer))
    }

    fn fields(self) -> io::Result<(u32, String)> {
        let Some(peer) = self.guest()? else {
            return Ok((1, String::new()));
        };
        if peer.port() == 0 {
            return Err(refused());
        }
        match self {
            Self::NativeProxy(ProxyKind::Http, _) => Ok((2, format!("http://{peer}"))),
            Self::NativeProxy(ProxyKind::Socks5, _) => Ok((3, format!("socks5://{peer}"))),
            Self::AuthenticatedRelay(port) if port >= 1024 => Ok((4, port.to_string())),
            _ => Err(refused()),
        }
    }
}

fn append(out: &mut Vec<u8>, value: &str, limit: usize) -> io::Result<()> {
    if value.len() > limit || value.chars().any(char::is_control) {
        return Err(refused());
    }
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

fn text(path: &Path) -> io::Result<&str> {
    path.to_str()
        .filter(|_| path.is_absolute())
        .ok_or_else(refused)
}

// A signed stock relay comparison still exercises ordinary sites. Only
// the independently selected public-origin control restricts destinations.
#[derive(Clone, Copy, Debug)]
pub(super) enum WebScope {
    Browser,
    PublicControl,
}

impl WebScope {
    pub fn for_transport(restricted: bool) -> Self {
        if restricted
            && cfg!(any(
                all(
                    target_os = "linux",
                    not(any(
                        feature = "posix-cef-release",
                        feature = "posix-cef-relay-control"
                    ))
                ),
                all(windows, feature = "windows-cef-comparison")
            ))
        {
            Self::PublicControl
        } else {
            Self::Browser
        }
    }

    fn accepts(self, url: &Url) -> bool {
        match self {
            Self::Browser => crate::profile::ordinary_page(url),
            Self::PublicControl => public_web::accepts(url),
        }
    }
}

pub(super) fn reserve(id: u32, target: &Url, scope: WebScope) -> io::Result<Vec<u8>> {
    if id < 2 || !scope.accepts(target) {
        return Err(refused());
    }
    let mut packet = id.to_le_bytes().to_vec();
    append(&mut packet, target.as_str(), 8192)?;
    Ok(packet)
}

pub(super) struct Launch<'a> {
    pub owner: &'a Owner,
    pub context: &'a Context,
    pub route: Route,
    // None means an independent diagnostic window. It never carries
    // a destination, persistent cache, authorization token or device grant.
    pub destination: Option<&'a Url>,
}

impl Launch<'_> {
    pub fn packet(&self) -> io::Result<Vec<u8>> {
        self.encode(false)
    }

    // Reserved for a platform build that explicitly reports restricted
    // transport (never an attempt to recover from Chrome route failure).
    pub fn restricted(&self) -> io::Result<Vec<u8>> {
        self.encode(true)
    }

    fn encode(&self, restricted: bool) -> io::Result<Vec<u8>> {
        let owner = self.owner;
        let private = self.context.cache().is_none();
        let diagnostic = self.destination.is_none();
        let relay = matches!(self.route, Route::AuthenticatedRelay(_));
        if owner.route_revision > i32::MAX as u64
            || !self.context.admits(owner, private)
            || !restricted && self.context.relay.is_some() != relay
            || restricted && (!relay || diagnostic)
            || diagnostic && (!private || relay)
            || self
                .destination
                .is_some_and(|url| !WebScope::for_transport(restricted).accepts(url))
        {
            return Err(refused());
        }
        let (kind, server) = self.route.fields()?;
        let mut packet = b"TAO3".to_vec();
        for value in [
            VERSION,
            15807,
            kind,
            if restricted { 2 } else { 1 },
            u32::from(private) | u32::from(diagnostic) << 1,
            owner.route_revision as u32,
        ] {
            packet.extend_from_slice(&value.to_le_bytes());
        }
        let ids = [
            self.context.launch,
            owner.host,
            owner.generation,
            owner.identity,
            owner.window,
            owner.surface,
        ];
        for (i, id) in ids.iter().enumerate() {
            if id.is_nil()
                || ids[..i].contains(id)
                || i == 0
                    && (id.get_version_num() != 4 || id.get_variant() != uuid::Variant::RFC4122)
            {
                return Err(refused());
            }
            packet.extend_from_slice(id.as_bytes());
        }
        append(&mut packet, &server, 100)?;
        #[cfg(windows)]
        let local = super::windows::launch_paths(self.context)?;
        #[cfg(windows)]
        let (root, cache) = (local.0.as_path(), local.1.as_deref());
        #[cfg(not(windows))]
        let (root, cache) = (self.context.root(), self.context.cache());
        append(&mut packet, text(root)?, 4096)?;
        append(
            &mut packet,
            cache.map(text).transpose()?.unwrap_or(""),
            4096,
        )?;
        append(
            &mut packet,
            self.destination.map(Url::as_str).unwrap_or(""),
            8192,
        )?;
        // Only the installed desktop request context needs the controller
        // set. Linux enforces it on the TAP itself. No environment or page
        // value is accepted by the native client for this list.
        #[cfg(any(windows, target_os = "macos"))]
        if !restricted && !diagnostic {
            let controls = taomni_browser_routing::browser_web::reserved_loopback_ports();
            if controls.is_empty() || controls.len() > 256 {
                return Err(refused());
            }
            packet.extend_from_slice(&(controls.len() as u32).to_le_bytes());
            for port in controls {
                packet.extend_from_slice(&port.to_le_bytes());
            }
        }
        Ok(packet)
    }

    pub fn proof(&self) -> io::Result<Zeroizing<[u8; 96]>> {
        let relay = self.context.relay.as_ref().ok_or_else(refused)?;
        if !relay.current()
            || self.destination.is_none()
            || self.route != Route::AuthenticatedRelay(relay.port)
        {
            return Err(refused());
        }
        token_proof(&relay.token)
    }
}

pub(super) fn token_proof(
    token: &taomni_egress_forwarder::ProxyToken,
) -> io::Result<Zeroizing<[u8; 96]>> {
    let mut proof = Zeroizing::new([0u8; 96]);
    for (field, value) in proof.chunks_exact_mut(32).zip([
        token
            .realm
            .strip_prefix(RELAY_REALM_PREFIX)
            .ok_or_else(refused)?,
        &token.username,
        &token.password,
    ]) {
        if value.len() != 32
            || !value
                .bytes()
                .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
        {
            return Err(refused());
        }
        field.copy_from_slice(value.as_bytes());
    }
    Ok(proof)
}

#[cfg(test)]
mod tests {
    use super::super::contexts::Root;
    use super::*;
    use uuid::Uuid;

    fn ordinary_suffix(raw: &str) -> Vec<u8> {
        let mut suffix = (raw.len() as u32).to_le_bytes().to_vec();
        suffix.extend_from_slice(raw.as_bytes());
        #[cfg(any(windows, target_os = "macos"))]
        {
            let controls = browser_web::reserved_loopback_ports();
            assert!(controls.contains(&1980));
            assert!(controls.windows(2).all(|pair| pair[0] < pair[1]));
            suffix.extend_from_slice(&(controls.len() as u32).to_le_bytes());
            suffix.extend(controls.into_iter().flat_map(u16::to_le_bytes));
        }
        suffix
    }

    #[test]
    fn fixed_upstreams_keep_the_selected_family_and_never_target_a_controller() {
        let resolve = |host: &str, port| {
            Route::resolve(
                &Network::Manual {
                    host: host.into(),
                    port,
                    kind: ProxyKind::Http,
                },
                None,
            )
        };
        for host in ["127.0.0.1", "[::1]", "[::ffff:127.0.0.1]", "127.0.0.5"] {
            assert!(resolve(host, 1980).is_err());
        }
        for host in [
            "tauri.localhost",
            "169.254.169.254",
            "[::ffff:169.254.169.254]",
        ] {
            assert!(resolve(host, 38555).is_err());
        }
        for (host, guest) in [("127.0.0.1", "10.0.2.2"), ("[::1]", "[fd00::2]")] {
            let route = resolve(host, 3128).unwrap();
            assert_eq!(
                route.endpoint().unwrap().to_string(),
                format!("{host}:3128")
            );
            let mapped = if cfg!(target_os = "linux") {
                guest
            } else {
                host
            };
            assert_eq!(route.fields().unwrap().1, format!("http://{mapped}:3128"));
            if cfg!(target_os = "linux") {
                assert!(resolve(guest, 3128).unwrap().guest().is_err());
            }
        }
    }

    #[test]
    fn direct_is_a_distinct_kind_not_a_zero_port_proxy() {
        assert_eq!(
            Route::resolve(&Network::Direct, None)
                .unwrap()
                .fields()
                .unwrap(),
            (1, String::new())
        );
        for network in [
            Network::Application,
            Network::Reconfigure,
            Network::Manual {
                host: "127.0.0.1".into(),
                port: 0,
                kind: ProxyKind::Http,
            },
        ] {
            assert!(Route::resolve(&network, None).is_err());
        }
        for (kind, wire) in [(ProxyKind::Http, 2), (ProxyKind::Socks5, 3)] {
            let route = Route::resolve(
                &Network::Manual {
                    host: "[2001:db8::1]".into(),
                    port: 8443,
                    kind,
                },
                None,
            )
            .unwrap();
            let (id, server) = route.fields().unwrap();
            assert_eq!(id, wire);
            assert!(server.ends_with("://[2001:db8::1]:8443"));
            assert!(
                Route::resolve(
                    &Network::Manual {
                        kind,
                        host: "user:secret@host".into(),
                        port: 8443,
                    },
                    None
                )
                .is_err()
            );
        }
        assert!(Route::AuthenticatedRelay(0).fields().is_err());
    }

    #[test]
    fn diagnostic_has_no_origin_or_session_cache_and_replies_cannot_retarget_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut owner = Owner {
            host: Uuid::new_v4(),
            generation: Uuid::new_v4(),
            identity: Uuid::new_v4(),
            window: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            route_revision: 24,
        };
        let root = Root::claim(&dir.path().canonicalize().unwrap(), &owner).unwrap();
        let normal = root.context(&owner, false).unwrap();
        let mut incognito = root.context(&owner, true).unwrap();
        let target = Url::parse("https://example.org/path").unwrap();
        let route = Route::NativeDirect;
        assert!(
            Launch {
                owner: &owner,
                context: &normal,
                route,
                destination: None
            }
            .packet()
            .is_err()
        );
        let launch = Launch {
            owner: &owner,
            context: &incognito,
            route,
            destination: None,
        };
        assert!(launch.restricted().is_err());
        let diagnostic = launch.packet().unwrap();
        assert_eq!(&diagnostic[..4], b"TAO3");
        assert_eq!(&diagnostic[20..24], &3_u32.to_le_bytes());
        assert_eq!(&diagnostic[28..44], incognito.launch.as_bytes());
        assert_eq!(&diagnostic[diagnostic.len() - 8..], &[0; 8]);
        assert!(launch.proof().is_err());
        let normal = Launch {
            owner: &owner,
            context: &normal,
            route,
            destination: Some(&target),
        };
        assert!(
            normal
                .packet()
                .unwrap()
                .ends_with(&ordinary_suffix(target.as_str()))
        );
        assert!(reserve(1, &target, WebScope::Browser).is_err());
        let local = Url::parse("http://127.0.0.1").unwrap();
        assert!(reserve(2, &local, WebScope::PublicControl).is_err());
        assert!(
            reserve(2, &local, WebScope::Browser)
                .unwrap()
                .ends_with(local.as_str().as_bytes())
        );
        for raw in [
            "https://www.google.com/",
            "http://127.0.0.1:38571/",
            "http://nas:8000/",
        ] {
            let address = Url::parse(raw).unwrap();
            assert!(
                Launch {
                    destination: Some(&address),
                    ..normal
                }
                .packet()
                .unwrap()
                .ends_with(&ordinary_suffix(raw))
            );
            assert!(reserve(2, &address, WebScope::Browser).is_ok());
            assert!(reserve(2, &address, WebScope::PublicControl).is_err());
        }
        for raw in [
            "http://127.0.0.1:1980/",
            "https://ipc.localhost/",
            "file:///etc/hosts",
        ] {
            let address = Url::parse(raw).unwrap();
            assert!(
                Launch {
                    destination: Some(&address),
                    ..normal
                }
                .packet()
                .is_err()
            );
            assert!(reserve(2, &address, WebScope::Browser).is_err());
        }
        incognito.launch = Uuid::nil();
        owner.route_revision = u64::MAX;
        assert!(
            Launch {
                owner: &owner,
                context: &incognito,
                route,
                destination: None
            }
            .packet()
            .is_err()
        );
    }
}
