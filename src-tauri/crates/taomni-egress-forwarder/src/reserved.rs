//! Shared reserved-origin policy used by admission and the loopback relay.
use url::Url;

/// True for application-internal origins and local control endpoints that a
/// web page must never reach: Tauri IPC/asset/plugin/preview aliases, cloud
/// metadata and running QA/dev control ports.
pub fn is_reserved_address(url: &Url) -> bool {
    use taomni_browser_routing::{
        address_space::{self, Space},
        browser_web,
    };
    use url::Host;
    let blocked = match url.host() {
        Some(Host::Domain(name)) => browser_web::reserved_name(name),
        Some(Host::Ipv4(ip)) => browser_web::reserved_ip(ip.into()),
        Some(Host::Ipv6(ip)) => browser_web::reserved_ip(ip.into()),
        None => true,
    };
    blocked
        || address_space::target(url) == Space::Loopback
            && url
                .port_or_known_default()
                .is_some_and(|port| browser_web::reserved_loopback_ports().contains(&port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_reserved_service_boundary_matches_browser_admission() {
        for address in [
            "http://work.localhost:1980/",
            "http://[::ffff:127.0.0.1]:1980/",
            "http://[::ffff:169.254.169.254]/",
            "http://0.0.0.0/",
            "https://tauri.localhost/",
        ] {
            assert!(
                is_reserved_address(&Url::parse(address).unwrap()),
                "{address}"
            );
        }
        for address in [
            "http://work.localhost:7131/",
            "http://127.example.org:1980/",
        ] {
            assert!(
                !is_reserved_address(&Url::parse(address).unwrap()),
                "{address}"
            );
        }
    }
}
