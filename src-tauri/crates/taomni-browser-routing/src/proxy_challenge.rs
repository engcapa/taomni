//! WebView2 identifies a proxy challenge by its proxy URI rather than by the
//! page URL. An ordinary site's sign-in is never answered with relay data.
use std::net::SocketAddr;
pub const RELAY_REALM_PREFIX: &str = "taomni-browser-";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    LocalRelay,
    Refuse,
    Site,
}
pub fn subject(addr: SocketAddr, realm: &str, uri: &str, challenge: &str) -> Subject {
    if !addr.ip().is_loopback() || !realm.starts_with(RELAY_REALM_PREFIX) {
        return Subject::Refuse;
    }
    let url = format!("http://{addr}");
    let ours = uri == url || uri.strip_suffix('/') == Some(&url);
    let expected = format!("Basic realm=\"{realm}\"");
    if ours && expected == challenge {
        Subject::LocalRelay
    } else if ours || challenge.contains(RELAY_REALM_PREFIX) {
        Subject::Refuse
    } else {
        Subject::Site
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_this_listener_uri_and_this_generation_of_realm_can_receive_a_token() {
        let addr = "127.0.0.1:40000".parse().unwrap();
        let realm = "taomni-browser-current";
        let challenge = "Basic realm=\"taomni-browser-current\"";
        for uri in ["http://127.0.0.1:40000", "http://127.0.0.1:40000/"] {
            assert_eq!(subject(addr, realm, uri, challenge), Subject::LocalRelay);
            assert_eq!(
                subject(addr, realm, uri, "Basic realm=\"taomni-browser-previous\""),
                Subject::Refuse
            );
            assert_eq!(
                subject(addr, realm, uri, "Basic realm=\"public-site\""),
                Subject::Refuse
            );
        }
        for uri in [
            "https://example.test/",
            "http://localhost:40000/",
            "http://127.0.0.1:40001/",
            "http://127.0.0.1:40000/sign-in",
            "http://127.0.0.1:40000/?q",
        ] {
            assert_eq!(subject(addr, realm, uri, challenge), Subject::Refuse);
        }
        assert_eq!(
            subject(
                addr,
                realm,
                "https://example.test/",
                "Basic realm=\"public-site\""
            ),
            Subject::Site
        );
    }
}
