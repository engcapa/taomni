use super::*;
use crate::pages::bootstrap::WebScope;
use taomni_browser_routing::browser_web;

#[derive(Clone, Copy)]
pub(super) struct Rule {
    pub v6: bool,
    pub permit: bool,
    pub weight: u8,
    pub protocol: Option<u8>,
    pub prefix: Option<(IpAddr, u8)>,
    pub port: Option<u16>,
    pub high_ports: bool,
}

impl Rule {
    pub(super) fn block(v6: bool) -> Self {
        Self {
            v6,
            permit: false,
            weight: 0,
            protocol: None,
            prefix: None,
            port: None,
            high_ports: false,
        }
    }

    fn peer(addr: SocketAddr, protocol: u8) -> Self {
        Self {
            v6: addr.is_ipv6(),
            permit: true,
            weight: 8,
            protocol: Some(protocol),
            prefix: Some((addr.ip(), if addr.is_ipv6() { 128 } else { 32 })),
            port: Some(addr.port()),
            high_ports: false,
        }
    }
}

// Match public_web::public_ip and address_space::ip_space at the actual
// connection. IPv6 starts with the sole allowed range 2000::/3, and IPv4
// mapped traffic is classified on the V4 ALE layer.
const DENIED: &[(&str, u8)] = &[
    ("0.0.0.0", 8),
    ("10.0.0.0", 8),
    ("100.64.0.0", 10),
    ("127.0.0.0", 8),
    ("169.254.0.0", 16),
    ("172.16.0.0", 12),
    ("192.0.0.0", 24),
    ("192.0.2.0", 24),
    ("192.88.99.0", 24),
    ("192.168.0.0", 16),
    ("198.18.0.0", 15),
    ("198.51.100.0", 24),
    ("203.0.113.0", 24),
    ("224.0.0.0", 3),
    ("8.8.8.8", 32),
    ("8.8.4.4", 32),
    ("2001::", 23),
    ("2001:db8::", 32),
    ("2001:4860::", 32),
    ("2002::", 16),
    ("3fff::", 20),
];

pub(super) struct Plan(pub Vec<Rule>);

// WFP still denies every unmentioned protocol and destination. Ordinary
// browser TCP reaches the same address spaces as browser_web::peer. WFP
// evaluates IPv4-mapped connections at the V4 ALE layer.
fn browser_tcp(rules: &mut Vec<Rule>) -> io::Result<()> {
    for (address, bits) in [("0.0.0.0", 8), ("224.0.0.0", 3), ("169.254.169.254", 32)] {
        rules.push(Rule {
            prefix: Some((address.parse().map_err(|_| failed())?, bits)),
            weight: 12,
            ..Rule::block(false)
        });
    }
    for v6 in [false, true] {
        for &port in browser_web::UNSAFE_PORTS {
            rules.push(Rule {
                protocol: Some(6),
                port: Some(port),
                weight: 12,
                ..Rule::block(v6)
            });
        }
    }
    for port in browser_web::reserved_loopback_ports() {
        for (address, bits) in [("127.0.0.0", 8), ("::1", 128)] {
            let ip: IpAddr = address.parse().map_err(|_| failed())?;
            rules.push(Rule {
                prefix: Some((ip, bits)),
                port: Some(port),
                weight: 12,
                ..Rule::block(ip.is_ipv6())
            });
        }
    }
    rules.push(Rule {
        protocol: Some(6),
        permit: true,
        weight: 4,
        ..Rule::block(false)
    });
    for (address, bits) in [("2000::", 3), ("fc00::", 7), ("fe80::", 9), ("::1", 128)] {
        rules.push(Rule {
            permit: true,
            protocol: Some(6),
            prefix: Some((address.parse().map_err(|_| failed())?, bits)),
            weight: 4,
            ..Rule::block(true)
        });
    }
    Ok(())
}

impl Plan {
    // A fresh diagnostic never inherits a registered datagram authority or
    // an authenticated relay. Before visibility and after revocation it has
    // no outbound permits, including DNS, localhost and the fixed proxy.
    pub(super) fn diagnostic(route: Route, stage: Stage) -> io::Result<Self> {
        if matches!(route, Route::AuthenticatedRelay(_)) {
            return Err(failed());
        }
        if stage != Stage::Visible {
            return Ok(Self(vec![Rule::block(false), Rule::block(true)]));
        }
        Self::build(route, &Peers(BTreeMap::new()), WebScope::PublicControl)
    }

    pub fn build(route: Route, peers: &Peers, scope: WebScope) -> io::Result<Self> {
        let mut rules = vec![Rule::block(false), Rule::block(true)];
        if let Some(endpoint) = route.endpoint() {
            if endpoint.port() == 0 || peers.0.contains_key(&endpoint) {
                return Err(failed());
            }
            rules.push(Rule::peer(endpoint, 6));
        } else if matches!(scope, WebScope::Browser) {
            browser_tcp(&mut rules)?;
        } else {
            for &(text, prefix) in DENIED {
                let ip: IpAddr = text.parse().map_err(|_| failed())?;
                rules.push(Rule {
                    prefix: Some((ip, prefix)),
                    weight: 12,
                    ..Rule::block(ip.is_ipv6())
                });
            }
            for v6 in [false, true] {
                for port in [80, 443, 1024] {
                    rules.push(Rule {
                        permit: true,
                        weight: 4,
                        protocol: Some(6),
                        prefix: if v6 {
                            Some(("2000::".parse().map_err(|_| failed())?, 3))
                        } else {
                            None
                        },
                        port: Some(port),
                        high_ports: port == 1024,
                        ..Rule::block(v6)
                    });
                }
            }
        }
        for (&endpoint, &protocol) in &peers.0 {
            // Page traffic, including QUIC, cannot bypass a fixed route.
            // Only independently enrolled ICE/TURN peers are shared.
            if protocol != Authority::Http3 || route == Route::NativeDirect {
                rules.push(Rule::peer(endpoint, 17));
            }
        }
        Ok(Self(rules))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(plan: &Plan, remote: SocketAddr, protocol: u8) -> bool {
        let ip = remote.ip();
        plan.0
            .iter()
            .filter(|r| {
                r.v6 == ip.is_ipv6()
                    && r.protocol.is_none_or(|p| p == protocol)
                    && r.port
                        .is_none_or(|p| p == remote.port() || r.high_ports && remote.port() >= p)
                    && r.prefix.is_none_or(|(v, n)| match (ip, v) {
                        (IpAddr::V4(a), IpAddr::V4(b)) => {
                            u32::from(a) & (u32::MAX << (32 - n)) == u32::from(b)
                        }
                        (IpAddr::V6(a), IpAddr::V6(b)) => {
                            u128::from(a) & (u128::MAX << (128 - n)) == u128::from(b)
                        }
                        _ => false,
                    })
            })
            .max_by_key(|r| r.weight)
            .is_some_and(|r| r.permit)
    }

    #[test]
    fn diagnostics_have_no_relay_datagrams_or_early_and_late_connections() {
        use taomni_browser_routing::portable::ProxyKind;
        let public = SocketAddr::from(([1, 1, 1, 1], 443));
        let proxy = SocketAddr::from(([127, 0, 0, 1], 30888));
        let fixed = Route::NativeProxy(ProxyKind::Http, proxy);
        for stage in [Stage::Sealed, Stage::Visible, Stage::Retired] {
            assert!(Plan::diagnostic(Route::AuthenticatedRelay(30888), stage).is_err());
            for route in [Route::NativeDirect, fixed] {
                let plan = Plan::diagnostic(route, stage).unwrap();
                let active = stage == Stage::Visible;
                assert_eq!(
                    allows(&plan, public, 6),
                    active && route == Route::NativeDirect
                );
                assert_eq!(allows(&plan, proxy, 6), active && route == fixed);
                for endpoint in [
                    public,
                    proxy,
                    "[::1]:443".parse().unwrap(),
                    "[2606:4700::1]:443".parse().unwrap(),
                ] {
                    assert!(!allows(&plan, endpoint, 17));
                    if !active || endpoint.ip().is_loopback() && endpoint != proxy {
                        assert!(!allows(&plan, endpoint, 6));
                    }
                }
            }
        }
    }

    #[test]
    fn ordinary_tcp_matches_the_application_and_fixed_routes_have_no_bypass() {
        let peers =
            Peers::parse("h3@1.1.1.1:443,ice@1.1.1.1:3478,turn@[2606:4700::1]:5349").unwrap();
        let direct = Plan::build(Route::NativeDirect, &peers, WebScope::Browser).unwrap();
        let fixed =
            Plan::build(Route::AuthenticatedRelay(32001), &peers, WebScope::Browser).unwrap();
        for raw in [
            "::",
            "::1",
            "fe80::1",
            "fd00::1",
            "fec0::1",
            "ff00::1",
            "127.0.0.1",
            "10.4.3.2",
            "8.8.8.8",
            "169.254.169.254",
            "192.168.0.1",
            "2001:4860:4860::8888",
            "1.1.1.1",
            "224.0.0.1",
            "0.0.0.0",
        ] {
            for port in [0, 22, 53, 80, 81, 443, 1980, 3000, 6000, 38571, 65535] {
                let addr = SocketAddr::new(raw.parse().unwrap(), port);
                assert_eq!(
                    allows(&direct, addr, 6),
                    browser_web::peer(addr, &browser_web::reserved_loopback_ports()),
                    "{addr}"
                );
                assert!(!allows(&fixed, addr, 6));
                assert!(!allows(&fixed, addr, 17));
                assert_eq!(allows(&direct, addr, 17), raw == "1.1.1.1" && port == 443);
            }
        }
        assert!(allows(&fixed, ([127, 0, 0, 1], 32001).into(), 6));
        assert!(allows(&fixed, ([1, 1, 1, 1], 3478).into(), 17));
    }

    #[test]
    fn direct_protects_both_address_families_and_a_proxy_cannot_bypass() {
        let peers =
            Peers::parse("h3@1.1.1.1:443,ice@1.1.1.1:3478,turn@[2606:4700::1]:5349").unwrap();
        let direct = Plan::build(Route::NativeDirect, &peers, WebScope::PublicControl).unwrap();
        let fixed = Plan::build(
            Route::AuthenticatedRelay(32001),
            &peers,
            WebScope::PublicControl,
        )
        .unwrap();
        for text in [
            "1.1.1.1",
            "2606:4700::1",
            "::1",
            "64:ff9b::1",
            "fe80::1",
            "fc01::1",
        ]
        .into_iter()
        .chain(DENIED.iter().map(|(ip, _)| *ip))
        {
            let ip: IpAddr = text.parse().unwrap();
            for port in [1, 22, 53, 80, 443, 1023, 1024, 8080, 65535] {
                let addr = SocketAddr::new(ip, port);
                assert_eq!(
                    allows(&direct, addr, 6),
                    public_web::public_ip(ip) && (matches!(port, 80 | 443) || port >= 1024),
                    "{addr}"
                );
                assert!(!allows(&fixed, addr, 6));
            }
        }
        for (port, direct_udp, fixed_udp) in
            [(443, true, false), (3478, true, true), (8800, false, false)]
        {
            let peer = ([1, 1, 1, 1], port).into();
            assert_eq!(allows(&direct, peer, 17), direct_udp);
            assert_eq!(allows(&fixed, peer, 17), fixed_udp);
        }
        assert!(allows(&fixed, ([127, 0, 0, 1], 32001).into(), 6));
        assert!(!allows(&fixed, ([127, 0, 0, 1], 32002).into(), 6));
    }
}
