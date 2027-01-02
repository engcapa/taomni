//! Ordinary sandboxed browsing. The public-only probe/diagnostic policy stays
//! in public_web. A valid URL is never a grant to launch or to bypass a proxy.
use crate::address_space::{Space, ip_space};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use url::{Host, Url};

// Chromium net/base/port_util.cc and Fetch's bad ports. Apply this at the
// process boundary too, including to requests forwarded by an HTTP relay.
// Proxy endpoints and the private DNS gateway are separate authorities.
pub const UNSAFE_PORTS: &[u16] = &[
    0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101,
    102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427,
    465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990,
    993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668,
    6669, 6697, 10080,
];

pub fn reserved_name(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    matches!(
        name,
        "asset.localhost"
            | "ipc.localhost"
            | "plugin.localhost"
            | "taomni.localhost"
            | "taomni-plugin.localhost"
            | "taomni-preview.localhost"
            | "tauri.localhost"
            | "wry.localhost"
            | "metadata.google.internal"
    ) || name.ends_with(".taomni.localhost")
        || name.ends_with(".tauri.localhost")
}

pub fn reserved_ip(ip: IpAddr) -> bool {
    ip_space(ip) == Space::Invalid || ip.to_canonical() == Ipv4Addr::new(169, 254, 169, 254)
}

/// Use a fresh snapshot when provisioning a gate. Diagnostic controls may be
/// assigned ephemeral ports by the launcher in addition to the dev server.
pub fn reserved_loopback_ports() -> Vec<u16> {
    let mut ports = vec![1980u16];
    for key in [
        "TAOMNI_QA_WEBDRIVER_PORT",
        "TAOMNI_QA_RESERVED_PORTS",
        "TAOMNI_DEV_URL",
        "TAOMNI_DEV_SERVER_PORT",
    ] {
        let Ok(value) = std::env::var(key) else {
            continue;
        };
        if key == "TAOMNI_DEV_URL" {
            if let Some(port) = Url::parse(&value).ok().and_then(|u| u.port()) {
                ports.push(port);
            }
        } else {
            ports.extend(
                value
                    .split(',')
                    .filter_map(|part| part.trim().parse::<u16>().ok().filter(|p| *p != 0)),
            );
        }
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

pub fn peer(address: SocketAddr, controls: &[u16]) -> bool {
    let ip = address.ip().to_canonical();
    !reserved_ip(ip)
        && UNSAFE_PORTS.binary_search(&address.port()).is_err()
        && !(ip.is_loopback() && controls.contains(&address.port()))
}

fn domain(name: &str, port: u16) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.len() <= 253
        && name.split('.').all(|s| !s.is_empty() && s.len() <= 63 &&
            s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
        && !reserved_name(name)
        // The Windows pinned HTTP fixture is never an ordinary DNS target.
        && name != "document.taomni.test"
        && !((name == "localhost" || name.ends_with(".localhost"))
            && reserved_loopback_ports().contains(&port))
}

pub fn endpoint(host: &str, port: u16) -> bool {
    if UNSAFE_PORTS.binary_search(&port).is_ok() {
        return false;
    }
    let ip = match host.parse::<IpAddr>() {
        Ok(ip) => ip,
        Err(_) => match Host::parse(host) {
            Ok(Host::Domain(name)) => return domain(&name, port),
            Ok(Host::Ipv4(ip)) => ip.into(),
            Ok(Host::Ipv6(ip)) => ip.into(),
            Err(_) => return false,
        },
    };
    !reserved_ip(ip)
        && !(ip.to_canonical().is_loopback() && reserved_loopback_ports().contains(&port))
}

pub fn accepts(url: &Url) -> bool {
    url.as_str().len() <= 8192
        && matches!(url.scheme(), "https" | "http")
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .host_str()
            .zip(url.port_or_known_default())
            .is_some_and(|(name, port)| endpoint(name, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_pages_cover_public_services_and_local_development_without_authorizing_probes() {
        for raw in [
            "https://www.google.com/search?q=hello",
            "https://fonts.gstatic.com/",
            "https://www.youtube.com/",
            "https://8.8.8.8/",
            "https://[2001:4860:4860::8888]/",
            "http://127.1:3000/",
            "http://[::1]:4300/",
            "http://[::ffff:127.0.0.1]/",
            "http://studio.localhost./",
            "http://[fd00::4]:8080/",
            "http://localhost:5173/",
            "http://10.0.0.1/",
            "http://192.168.1.1:81/",
            "http://build-box:9000/",
            "http://打印机.local/",
            "http://studio_test.internal/",
        ] {
            let url = Url::parse(raw).unwrap();
            assert!(accepts(&url), "{raw}");
            assert!(!crate::public_web::accepts(&url), "{raw}");
        }
    }

    #[test]
    fn canonicalization_never_exposes_control_origins_or_unsafe_transports() {
        for raw in [
            "file:///tmp/foo",
            "javascript:alert(1)",
            "https://name:pass@localhost/",
            "http://tauri.localhost./",
            "http://work.taomni.localhost/",
            "http://IPC.LOCALHOST/",
            "http://0x7f000001:1980/",
            "http://dev.localhost:1980/",
            "http://[::ffff:7f00:1]:1980/",
            "http://[::ffff:a9fe:a9fe]/",
            "http://169.254.169.254/",
            "http://metadata.google.internal./",
            "http://document.taomni.test:6053/",
            "http://127.0.0.1:22/",
            "https://example.org:6000/",
            "http://0.0.0.0/",
            "http://[::]/",
        ] {
            assert!(!accepts(&Url::parse(raw).unwrap()), "{raw}");
        }
        assert!(UNSAFE_PORTS.windows(2).all(|ports| ports[0] < ports[1]));
        for port in UNSAFE_PORTS {
            assert!(!endpoint("example.org", *port));
        }
        assert!(!peer("127.0.0.1:7001".parse().unwrap(), &[7001]));
        assert!(peer("10.40.1.2:7001".parse().unwrap(), &[7001]));
    }
}
