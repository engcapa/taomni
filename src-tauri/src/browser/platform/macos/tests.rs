use super::*;
use crate::browser::network::EgressMode;

#[test]
fn profile_identifier_is_deterministic_16_bytes() {
    let a = environment::identifier_from_profile_id("0123456789abcdef");
    let b = environment::identifier_from_profile_id("0123456789abcdef");
    let c = environment::identifier_from_profile_id("fedcba9876543210");
    assert_eq!(a.len(), 16);
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(&a[..8], &a[8..]);
    assert_eq!(&a[..4], &[0x01, 0x23, 0x45, 0x67]);
}

#[test]
fn invalid_hex_profile_id_is_zero_padded_not_panicking() {
    let bytes = environment::identifier_from_profile_id("xyz");
    assert_eq!(bytes, [0u8; 16]);
}

#[test]
fn proxy_route_spec_rejects_credentials_and_unknown_kinds() {
    let route = |kind: &str, user: &str, pass: &str| ResolvedEgress {
        mode: EgressMode::Custom,
        proxy: Some(crate::proxy::ResolvedProxy {
            kind: kind.into(),
            host: "127.0.0.1".into(),
            port: 8080,
            username: user.into(),
            password: pass.into(),
        }),
        label: "custom".into(),
        version: "v1".into(),
    };
    let auth = environment::build_route(&route("http", "u", "p"));
    // On macOS <14 build_route fails earlier with routes unavailable; on 14+
    // the credentialed route is rejected. Both are fail-closed errors.
    assert!(auth.is_err());
    let kind = environment::build_route(&route("ftp", "", ""));
    assert!(kind.is_err());
    let direct = ResolvedEgress::direct(EgressMode::None);
    // Direct is only accepted when routes are available and no system proxy
    // is enabled; never silently treated as direct otherwise.
    let spec = environment::build_route(&direct);
    if environment::routes_available() {
        if let Err(error) = spec {
            assert_eq!(error.detail_id.as_deref(), Some("system-proxy-present"));
        }
    } else {
        assert_eq!(
            spec.unwrap_err().detail_id.as_deref(),
            Some("proxy-routes-unavailable")
        );
    }
}

#[test]
fn changing_a_live_route_requires_rebuild_before_the_new_route_is_installed() {
    let paths = ProfilePaths::isolated(std::path::Path::new("/profile"));
    let driver = PlatformDriver::new(paths);
    let route = |url: Option<&str>| environment::RouteSpec {
        proxy_url: url.map(str::to_string),
    };
    let direct = route(None);
    let app = route(Some("socks5://127.0.0.1:8001"));
    let custom = route(Some("socks5://127.0.0.1:8002"));
    let inner = &driver.inner;
    inner.install_route(direct.clone()).unwrap();
    for next in [app, custom, direct] {
        let current = inner.route_snapshot().unwrap();
        inner.view_count.store(1, Ordering::SeqCst);
        inner.install_route(current.clone()).unwrap();
        let error = inner.install_route(next.clone()).unwrap_err();
        assert_eq!(error.detail_id.as_deref(), Some("route-restart-required"));
        assert_eq!(inner.route_snapshot().unwrap(), current);
        assert!(!inner.is_blocked());

        inner.view_count.store(0, Ordering::SeqCst);
        driver.block_network().unwrap();
        assert!(inner.is_blocked());
        inner.install_route(next.clone()).unwrap();
        assert_eq!(inner.route_snapshot().unwrap(), next);
        assert!(!inner.is_blocked());
    }
}
