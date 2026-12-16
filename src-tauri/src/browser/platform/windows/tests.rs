use super::*;
use crate::browser::network::EgressMode;

fn proxy_route(
    kind: &str,
    host: &str,
    port: u16,
    username: &str,
    password: &str,
    version: &str,
) -> ResolvedEgress {
    ResolvedEgress {
        mode: EgressMode::Custom,
        proxy: Some(crate::proxy::ResolvedProxy {
            kind: kind.into(),
            host: host.into(),
            port,
            username: username.into(),
            password: password.into(),
        }),
        label: "custom".into(),
        version: version.into(),
    }
}

#[test]
fn direct_route_builds_no_proxy_and_proxy_route_uses_upstream_endpoint() {
    let direct = build_route(&ResolvedEgress::direct(EgressMode::None)).unwrap();
    assert!(direct.1.is_none());
    let built = build_route(&proxy_route("http", "127.0.0.1", 9, "", "", "v1")).unwrap();
    assert_eq!(built.1.as_deref(), Some("http://127.0.0.1:9"));
    let socks = build_route(&proxy_route("socks5", "127.0.0.1", 1080, "", "", "v2")).unwrap();
    assert_eq!(socks.1.as_deref(), Some("socks5://127.0.0.1:1080"));
}

#[test]
fn credentialed_proxy_is_rejected_without_direct_fallback() {
    let route = proxy_route("http", "127.0.0.1", 8080, "u", "p", "v3");
    let error = build_route(&route).unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("proxy-auth"));
}

#[test]
fn unknown_proxy_kind_is_rejected() {
    let route = proxy_route("ftp", "127.0.0.1", 21, "", "", "v4");
    let error = build_route(&route).unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
}
