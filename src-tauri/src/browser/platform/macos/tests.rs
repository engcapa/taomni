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
fn proxy_route_leases_credentials_only_on_supported_systems_and_rejects_unknown_kinds() {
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
    if environment::routes_available() {
        let plan = auth.unwrap();
        assert!(plan.authenticated);
        assert_eq!(plan.endpoint.unwrap().url(), "http://127.0.0.1:8080");
    } else {
        assert_eq!(
            auth.unwrap_err().detail_id.as_deref(),
            Some("proxy-routes-unavailable")
        );
    }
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
fn navigation_readiness_requires_a_current_unblocked_route_lease() {
    let dir = tempfile::tempdir().unwrap();
    let driver = PlatformDriver::new(ProfilePaths::isolated(dir.path()));
    let inner = &driver.inner;
    assert!(!inner.route_configured());

    // Exercise the readiness boundary independently of this Mac's PAC/system settings.
    // A direct lease has no endpoint but is explicitly configured.
    let route = ResolvedEgress::direct(EgressMode::None);
    let plan = crate::browser::platform::native_proxy::plan(&route).unwrap();
    inner.route.lock().unwrap().lease = Some(Lease::prepare(plan, &route).unwrap());
    assert!(inner.route_configured());
    assert!(!inner.route_is_proxy());

    // Blocking starts before the old listener or store finishes retiring.
    inner.blocked.store(true, Ordering::SeqCst);
    assert!(!inner.route_configured());
    driver.block_network().unwrap();
    assert!(inner.route.lock().unwrap().lease.is_none());
    assert!(!inner.route_configured());
}
