//! Destination rules shared by Core, page admission and the authenticated
//! relay. DNS names must still be checked at the actual direct connection.
use crate::address_space::{Space, ip_space};
use std::net::IpAddr;
use url::{Host, Url};

pub fn public_ip(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    if ip_space(ip) != Space::OtherIp {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => !matches!(
            v4.octets(),
            [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [198, 18 | 19, _, _]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
                | [8, 8, 8, 8]
                | [8, 8, 4, 4]
        ),
        IpAddr::V6(v6) => !matches!(
            v6.segments(),
            [0x2001, 0..=0x1ff | 0xdb8 | 0x4860, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..]
        ),
    }
}

/// Do not resolve or forward excluded service names, including subresources.
/// Match labels, so an unrelated site containing a substring is unaffected.
fn name_allowed(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    if !name.contains('.')
        || name.len() > 253
        || name.ends_with(".home.arpa")
        || name == "home.arpa"
    {
        return false;
    }
    if matches!(
        name.rsplit('.').next(),
        Some(
            "localhost"
                | "local"
                | "internal"
                | "test"
                | "invalid"
                | "example"
                | "onion"
                | "lan"
                | "home"
                | "corp"
        )
    ) {
        return false;
    }
    name.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !matches!(
                label,
                "google"
                    | "googleapis"
                    | "gstatic"
                    | "googleusercontent"
                    | "googlesyndication"
                    | "googleadservices"
                    | "googletagmanager"
                    | "googletagservices"
                    | "google-analytics"
                    | "googlevideo"
                    | "googleweblight"
                    | "doubleclick"
                    | "youtube"
                    | "youtube-nocookie"
                    | "ytimg"
                    | "gvt1"
                    | "gvt2"
                    | "recaptcha"
                    | "googleoptimize"
                    | "googledrive"
                    | "googlemail"
                    | "adservice-google"
            )
    })
}

pub fn endpoint(host: &str, port: u16) -> bool {
    if !(matches!(port, 80 | 443) || port >= 1024) {
        return false;
    }
    if let Ok(ip) = host.parse() {
        return public_ip(ip);
    }
    match Host::parse(host) {
        Ok(Host::Domain(name)) => name_allowed(&name),
        Ok(Host::Ipv4(ip)) => public_ip(ip.into()),
        Ok(Host::Ipv6(ip)) => public_ip(ip.into()),
        Err(_) => false,
    }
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
    fn browser_addresses_are_not_a_site_list() {
        for raw in [
            "https://www.bing.com/",
            "http://shop.example.org:8080/x?q=1",
            "https://中国.中国/",
            "https://notgoogle.example.net/",
        ] {
            assert!(accepts(&Url::parse(raw).unwrap()), "{raw}");
        }
        for raw in [
            "file:///x",
            "https://user:pass@example.org/",
            "https://127.1/",
            "https://[::ffff:192.168.1.2]/",
            "http://169.254.169.254/",
            "http://tauri.localhost./",
            "http://a.local/",
            "https://document.taomni.test:6053/",
            "http://10.1.2.3/",
            "https://fonts.googleapis.com/",
            "https://WWW.GOOGLE.COM.HK./",
            "https://img.gstatic.com/",
            "http://203.0.113.2/",
            "http://a.example.com:25/",
        ] {
            assert!(!accepts(&Url::parse(raw).unwrap()), "{raw}");
        }
    }
}
