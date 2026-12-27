//! The local HTML resource loader owns sockets. Apply the address gate at the
//! actual direct egress, or decline remote DNS we cannot verify. Never use a
//! local lookup to predict the answer that a configured proxy would choose.
use super::transport::validate_resource_url;
use crate::browser::policy::is_reserved_address;
use crate::viewer::network::resource_builder;
use std::net::{IpAddr, SocketAddr};
use taomni_browser_routing::address_space::{Space, ip_space, target};
use url::{Host, Url};

pub(crate) fn development_origin(raw: &str) -> Result<String, String> {
    if raw.len() > 512 || raw.chars().any(char::is_control) {
        return Err("Invalid development origin".into());
    }
    let input = Url::parse(raw.trim()).map_err(|_| "Invalid development origin")?;
    if input.path() != "/" || input.query().is_some() || input.fragment().is_some() {
        return Err("Use an origin without path, query or fragment".into());
    }
    let url = validate_resource_url(input.as_str())?;
    if !matches!(target(&url), Space::Loopback | Space::Local) {
        return Err("Use one local development origin".into());
    }
    Ok(url.origin().ascii_serialization())
}

fn denial() -> String {
    "permission: This preview has no grant for this local address".into()
}

fn approve_endpoint(url: &Url, ip: IpAddr, approved: bool) -> bool {
    let mut u = url.clone();
    let normalized = match ip {
        IpAddr::V6(v) => v.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        _ => ip,
    };
    if u.set_ip_host(normalized).is_err()
        || is_reserved_address(&u)
        || crate::viewer::loopback::is_own_url(&u)
    {
        return false;
    }
    match ip_space(normalized) {
        Space::OtherIp => true,
        Space::Loopback | Space::Local => approved,
        _ => false,
    }
}

pub(super) async fn client(
    url: &Url,
    via_proxy: bool,
    configured: &reqwest::Client,
    grant: Option<&str>,
) -> Result<reqwest::Client, String> {
    let space = target(url);
    let approved = matches!(space, Space::Local | Space::Loopback)
        && grant == Some(url.origin().ascii_serialization().as_str());
    if space == Space::Invalid || (matches!(space, Space::Local | Space::Loopback) && !approved) {
        return Err(denial());
    }
    let Some(host) = url.host() else {
        return Err(denial());
    };
    match host{
        Host::Ipv4(ip) if approve_endpoint(url,ip.into(),approved)=>return Ok(configured.clone()),
        Host::Ipv6(ip) if approve_endpoint(url,ip.into(),approved)=>return Ok(configured.clone()),
        Host::Ipv4(_)|Host::Ipv6(_)=>return Err(denial()),
        Host::Domain(_) if via_proxy=>return Err("permission: The selected proxy cannot verify the address of this named preview resource. No direct connection or local DNS lookup was attempted.".into()),
        Host::Domain(_)=>{}
    }
    let host = url.host_str().ok_or_else(denial)?;
    let port = url.port_or_known_default().ok_or_else(denial)?;
    let mut ips = Vec::new();
    for socket in tokio::net::lookup_host((host, port)).await.map_err(
        |_| "permission: Cannot resolve the preview resource on the selected direct route",
    )? {
        if !approve_endpoint(url, socket.ip(), approved) || ips.len() >= 64 {
            return Err(denial());
        }
        if !ips.contains(&socket) {
            ips.push(socket);
        }
    }
    pinned(host, &ips)
}

fn pinned(host: &str, ips: &[SocketAddr]) -> Result<reqwest::Client, String> {
    if ips.is_empty() {
        return Err(denial());
    }
    // Only the approved answers can be dialed. Keep the original URL for
    // HTTP Host, TLS verification and SNI; a later redirect is checked again.
    resource_builder(None, reqwest::redirect::Policy::none())?
        .resolve_to_addrs(host, ips)
        .build()
        .map_err(|_| "permission: Cannot initialize the selected direct route".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grants_name_one_local_origin_without_userinfo_port_wildcards_or_query() {
        assert_eq!(
            development_origin("http://localhost:7111/").unwrap(),
            "http://localhost:7111"
        );
        for raw in [
            "http://localhost:1980/",
            "https://docs.example.org/",
            "http://localhost:7111/app",
            "http://localhost:7111/?q=1",
            "http://localhost:7111/#x",
            "http://user@localhost:7111/",
            "http://0.0.0.0/",
            "http://tauri.localhost/",
        ] {
            assert!(development_origin(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn actual_direct_peer_needs_scope_and_never_uses_reserved_services() {
        let u = Url::parse("https://resources.example.org/css").unwrap();
        assert!(!approve_endpoint(&u, "127.0.0.1".parse().unwrap(), false));
        assert!(!approve_endpoint(&u, "fd00::1".parse().unwrap(), false));
        assert!(approve_endpoint(&u, "8.8.8.8".parse().unwrap(), false));
        let dev = Url::parse("http://qa.localhost:1980/css").unwrap();
        assert!(!approve_endpoint(&dev, "127.22.0.3".parse().unwrap(), true));
        assert!(!approve_endpoint(
            &u,
            "::ffff:169.254.169.254".parse().unwrap(),
            true
        ));
    }

    #[tokio::test]
    async fn proxy_dns_uses_no_local_resolution_or_fallback_and_unmeasured_ip_is_not_guessed() {
        let c = crate::viewer::network::resource_client(None, reqwest::redirect::Policy::none())
            .unwrap();
        assert!(
            client(
                &Url::parse("https://public.example.invalid/a").unwrap(),
                true,
                &c,
                None
            )
            .await
            .unwrap_err()
            .contains("No direct connection")
        );
        assert!(
            client(
                &Url::parse("http://127.0.0.1:7111/a").unwrap(),
                false,
                &c,
                None
            )
            .await
            .is_err()
        );
        assert!(
            client(
                &Url::parse("http://127.0.0.1:7111/a").unwrap(),
                false,
                &c,
                Some("http://127.0.0.1:7111")
            )
            .await
            .is_ok()
        );
    }
}
