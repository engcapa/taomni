//! Core URL-address classification. No DNS lookup, route change or network I/O.
//! A DNS name is not evidence about the IP selected at the actual egress.
use std::net::IpAddr;
use url::{Host, Url};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    Invalid,
    Loopback,
    Local,
    OtherIp,
    NameAtExit,
}

pub fn ip_space(ip: IpAddr) -> Space {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            if a == 0 || a >= 224 {
                Space::Invalid
            } else if ip.is_loopback() {
                Space::Loopback
            } else if ip.is_private() || ip.is_link_local() || (a == 100 && (64..128).contains(&b))
            {
                Space::Local
            } else {
                Space::OtherIp
            }
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return ip_space(IpAddr::V4(v4));
            }
            let s = ip.segments();
            if ip.is_unspecified() || ip.is_multicast() {
                Space::Invalid
            } else if ip.is_loopback() {
                Space::Loopback
            } else if ip.is_unique_local() || ip.is_unicast_link_local() || s[0] & 0xffc0 == 0xfec0
            {
                Space::Local
            } else if s[0] & 0xe000 != 0x2000 {
                // Non-global, transition or otherwise unclassified address.
                Space::Invalid
            } else {
                Space::OtherIp
            }
        }
    }
}

pub fn target(url: &Url) -> Space {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip_space(ip.into()),
        Some(Host::Ipv6(ip)) => ip_space(ip.into()),
        Some(Host::Domain(host)) => {
            let host = host.trim_end_matches('.');
            if host == "localhost" || host.ends_with(".localhost") {
                Space::Loopback
            } else if !host.contains('.')
                || host.ends_with(".local")
                || host.ends_with(".home.arpa")
                || host == "home.arpa"
            {
                Space::Local
            } else {
                Space::NameAtExit
            }
        }
        None => Space::Invalid,
    }
}

pub fn protected(url: &Url) -> bool {
    matches!(target(url), Space::Invalid | Space::Loopback | Space::Local)
}

/// Fetch Metadata comes from the original native request, not renderer IPC.
pub fn native_same_origin<'a>(fetch_site: Option<&str>, dest: &'a str) -> Option<&'a str> {
    (fetch_site == Some("same-origin")).then_some(dest)
}

fn http(raw: &str) -> Option<Url> {
    let mut u = Url::parse(raw).ok()?;
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some()
    {
        return None;
    }
    u.set_fragment(None);
    Some(u)
}

/// Upper bound on local-address access in one physical native view. A pending
/// explicit load grants only its exact target, not an origin-wide first request.
/// A site, redirect, failed request or remote caller cannot manufacture this grant.
#[derive(Default, Debug)]
pub struct DevelopmentOrigin {
    pending: Option<Url>,
    committed: Option<url::Origin>,
}

impl DevelopmentOrigin {
    pub fn issue(&mut self, raw: &str) {
        self.committed = None;
        self.pending = http(raw).filter(|u| matches!(target(u), Space::Loopback | Space::Local));
    }

    pub fn committed(&mut self, raw: &str) {
        let url = http(raw);
        let origin = url.as_ref().map(Url::origin);
        if self
            .pending
            .as_ref()
            .is_some_and(|u| Some(u) == url.as_ref())
        {
            self.committed = origin;
        } else if self.committed != origin {
            self.committed = None;
        }
        self.pending = None;
    }

    /// Eligibility for a later native initiator check. Matching the destination
    /// alone never supplies the source required by `admits`.
    pub fn matches_committed_origin(&self, destination: &Url) -> bool {
        self.pending.is_none() && self.committed.as_ref() == Some(&destination.origin())
    }

    /// Only for a user-selected, previously committed native history pair.
    /// Return a separate, exact Core request, never a synthetic initiator or a
    /// change to the live document grant. Callers must prove item identity.
    pub fn selected_history(&self, current: &str, destination: &str) -> Option<Self> {
        let active = self.committed.as_ref()?;
        let from = http(current)?;
        let to = http(destination)?;
        if self.pending.is_some() || from.origin() != *active || to.origin() != *active {
            return None;
        }
        Some(Self {
            pending: Some(to),
            committed: None,
        })
    }

    pub fn admits(
        &self,
        target_url: &Url,
        source: Option<&str>,
        original_document_request: bool,
    ) -> bool {
        match target(target_url) {
            Space::Invalid => false,
            Space::OtherIp | Space::NameAtExit => true,
            Space::Loopback | Space::Local => {
                let mut dest = target_url.clone();
                dest.set_fragment(None);
                (original_document_request && self.pending.as_ref() == Some(&dest))
                    || self.committed.as_ref().is_some_and(|origin| {
                        *origin == dest.origin()
                            && source.and_then(http).is_some_and(|s| s.origin() == *origin)
                    })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn classify_without_resolving_names_or_collapsing_special_endpoints() {
        for (raw, result) in [
            ("http://studio.localhost.:8040/", Space::Loopback),
            ("http://[::1]/", Space::Loopback),
            ("http://[::ffff:127.0.0.4]/", Space::Loopback),
            ("http://127.42.1.2/", Space::Loopback),
            ("http://gateway.local/", Space::Local),
            ("http://lab.home.arpa/", Space::Local),
            ("http://machine/", Space::Local),
            ("http://192.168.2.3/", Space::Local),
            ("http://[fd00::1]/", Space::Local),
            ("http://[fe80::22]/", Space::Local),
            ("http://100.64.0.1/", Space::Local),
            ("http://0.0.0.0/", Space::Invalid),
            ("http://[ff01::1]/", Space::Invalid),
            ("https://docs.example.org/", Space::NameAtExit),
            ("http://127.0.0.1.example.org/", Space::NameAtExit),
            ("https://8.8.8.8/", Space::OtherIp),
        ] {
            assert_eq!(target(&u(raw)), result, "{raw}");
        }
    }

    #[test]
    fn only_exact_browser_generated_same_origin_metadata_identifies_the_initiator() {
        let dest = "http://localhost:7331/";
        assert_eq!(native_same_origin(Some("same-origin"), dest), Some(dest));
        for v in [
            None,
            Some("same-site"),
            Some("cross-site"),
            Some("none"),
            Some("same-origin,cross-site"),
        ] {
            assert_eq!(native_same_origin(v, dest), None);
        }
    }

    #[test]
    fn typing_one_document_does_not_approve_redirects_other_ports_frames_or_remote_sources() {
        let original = "http://localhost:7331/demo#intro";
        let local = u("http://localhost:7331/demo");
        let asset = u("http://localhost:7331/assets/a.css");
        let mut s = DevelopmentOrigin::default();
        assert!(!s.admits(&local, Some(original), true));
        s.issue(original);
        assert!(s.admits(&local, None, true));
        assert!(!s.admits(&local, None, false));
        assert!(!s.admits(&asset, None, true));
        s.committed(original);
        assert!(s.admits(&asset, Some(original), false));
        assert!(!s.admits(&asset, None, false));
        assert!(!s.admits(&asset, Some("https://docs.example.org"), false));
        assert!(!s.admits(&u("http://localhost:7332/"), Some(original), true));
        s.committed("https://docs.example.org");
        assert!(!s.admits(&local, Some(original), true));
        s.issue(original);
        s.committed("http://localhost:7331/different");
        assert!(!s.admits(&local, Some(original), true));
        s.issue("http://0.0.0.0/");
        assert!(!s.admits(&u("http://0.0.0.0/"), None, true));
    }

    #[test]
    fn selected_history_is_one_exact_request_within_the_current_committed_origin() {
        let a = "http://localhost:7331/a";
        let b = "http://localhost:7331/b";
        let mut live = DevelopmentOrigin::default();
        live.issue(a);
        assert!(live.selected_history(a, b).is_none());
        live.committed(a);
        let h = live.selected_history(a, b).unwrap();
        assert!(h.admits(&u(b), None, true));
        assert!(!h.admits(&u(b), None, false));
        assert!(!h.admits(&u(a), Some(a), true));
        assert!(!live.admits(&u(b), None, true));
        for other in [
            "http://localhost:7332/b",
            "https://localhost:7331/b",
            "http://127.0.0.1:7331/b",
            "http://example.org/b",
            "about:blank",
        ] {
            assert!(live.selected_history(other, b).is_none());
            assert!(live.selected_history(a, other).is_none());
        }
        live.issue("https://example.org");
        assert!(live.selected_history(a, b).is_none());
    }
}

/// WKWebsiteDataStore configuration alone did not enforce the HTTP CONNECT
/// route for plain HTTP loopback documents. Only the destination matters:
/// the proxy itself can legitimately be a local authenticated relay.
pub fn wk_requires_loopback_proof(
    destination: &str,
    proxy: Option<crate::proxy_endpoint::ProxyKind>,
) -> bool {
    proxy == Some(crate::proxy_endpoint::ProxyKind::Http)
        && Url::parse(destination)
            .is_ok_and(|url| url.scheme() == "http" && target(&url) == Space::Loopback)
}

#[cfg(test)]
mod wk_route_tests {
    use super::*;
    use crate::proxy_endpoint::ProxyKind;

    #[test]
    fn configuration_readback_cannot_authorize_http_loopback_via_connect() {
        for url in [
            "http://127.0.0.1:7272/",
            "http://127.0.0.2/",
            "http://localhost./",
            "http://preview.localhost/",
            "http://[::1]/",
            "http://[::ffff:7f00:1]/",
        ] {
            assert!(
                wk_requires_loopback_proof(url, Some(ProxyKind::Http)),
                "{url}"
            );
            assert!(!wk_requires_loopback_proof(url, None));
        }
    }

    #[test]
    fn this_check_makes_no_claim_about_other_hosts_or_transports() {
        for url in [
            "https://localhost:7272/",
            "http://localhost.example.org/",
            "http://example.org/127.0.0.1",
            "https://example.org/",
        ] {
            assert!(!wk_requires_loopback_proof(url, Some(ProxyKind::Http)));
        }
        assert!(!wk_requires_loopback_proof(
            "http://127.0.0.1/",
            Some(ProxyKind::Socks5)
        ));
    }
}
