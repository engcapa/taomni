//! Shared reserved-origin policy used by admission and the loopback relay.
use url::Url;

/// True for application-internal origins and local control endpoints that a
/// web page must never reach: Tauri IPC/asset/plugin/preview aliases, cloud
/// metadata and running QA/dev control ports.
pub fn is_reserved_address(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let space = taomni_browser_routing::address_space::target(url);
    if space == taomni_browser_routing::address_space::Space::Invalid
        || url.host().is_some_and(|h| match h {
            url::Host::Ipv4(ip) => ip.octets() == [169, 254, 169, 254],
            url::Host::Ipv6(ip) => ip
                .to_ipv4_mapped()
                .is_some_and(|v| v.octets() == [169, 254, 169, 254]),
            _ => false,
        })
        || host == "metadata.google.internal"
    {
        return true;
    }
    let reserved_hosts = [
        "tauri.localhost",
        "ipc.localhost",
        "asset.localhost",
        "taomni.localhost",
        "taomni-plugin.localhost",
        "taomni-preview.localhost",
        "wry.localhost",
        "plugin.localhost",
    ];
    if reserved_hosts.iter().any(|reserved| host == *reserved) {
        return true;
    }
    if host.ends_with(".taomni.localhost") || host.ends_with(".tauri.localhost") {
        return true;
    }
    let loopback = space == taomni_browser_routing::address_space::Space::Loopback;
    if loopback {
        if let Some(port) = url.port_or_known_default() {
            if reserved_loopback_ports().contains(&port) {
                return true;
            }
        }
    }
    false
}

fn reserved_loopback_ports() -> Vec<u16> {
    // The Tauri dev URL default plus QA WebDriver/control ports and any
    // explicitly configured reserved local ports.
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
            if let Ok(url) = Url::parse(&value) {
                if let Some(port) = url.port() {
                    ports.push(port);
                }
            }
            continue;
        }
        for part in value.split(',') {
            if let Ok(port) = part.trim().parse::<u16>() {
                if port != 0 {
                    ports.push(port);
                }
            }
        }
    }
    ports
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
