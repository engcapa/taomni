use super::*;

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
    fn block(v6: bool) -> Self {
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

impl Plan {
    pub fn build(route: Route, peers: &Peers) -> io::Result<Self> {
        let mut rules = vec![Rule::block(false), Rule::block(true)];
        if let Some(endpoint) = route.endpoint() {
            if endpoint.port() == 0 || peers.0.contains_key(&endpoint) {
                return Err(failed());
            }
            rules.push(Rule::peer(endpoint, 6));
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
    fn direct_protects_both_address_families_and_a_proxy_cannot_bypass() {
        let peers =
            Peers::parse("h3@1.1.1.1:443,ice@1.1.1.1:3478,turn@[2606:4700::1]:5349").unwrap();
        let direct = Plan::build(Route::NativeDirect, &peers).unwrap();
        let fixed = Plan::build(Route::AuthenticatedRelay(32001), &peers).unwrap();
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
