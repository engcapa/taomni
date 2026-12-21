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

#[test]
fn navigation_completion_matches_admitted_id_and_epoch_only() {
    use super::super::navigation::NavigationGate;
    let mut gate = NavigationGate::new(2);
    assert!(gate.admit_start(2, 7, Some("https://example.org/a".into())));
    assert_eq!(gate.accept_completion(2, Some(7)), Some(2));
    assert_eq!(gate.accept_completion(2, Some(8)), None);
    assert_eq!(gate.accept_completion(2, None), None);
    assert_eq!(gate.accept_completion(1, Some(7)), None);
    assert_eq!(gate.accept_completion(1, None), None);
}

#[test]
fn completion_without_source_changed_commits_and_unblocks_next_navigation() {
    use super::super::navigation::{NavigationGate, SourceDecision};
    use super::view_guard::apply_navigation_completion;
    let mut gate = NavigationGate::new(3);
    let a = "https://example.org/same";
    let b = "https://example.org/next";
    assert!(gate.admit_start(3, 10, Some(a.into())));
    // NavigationStarting(B) -> NavigationCompleted(success), no SourceChanged
    // (reload/same-URL navigation in WebView2).
    assert_eq!(
        apply_navigation_completion(&mut gate, 3, Some(10), true),
        Some(3)
    );
    assert!(gate.active().is_some_and(|active| active.committed));
    // Next legal in-page link C with a different NavigationId is admitted.
    assert!(gate.admit_start(3, 11, Some(b.into())));
    assert_eq!(
        apply_navigation_completion(&mut gate, 3, Some(11), true),
        Some(3)
    );
    // Same-document history after success is accepted by the same gate.
    assert!(matches!(
        gate.accept_source_change(3, false, b),
        SourceDecision::Accept {
            newly_committed: false,
            ..
        }
    ));
    // A failed/cancelled completion retires the id and still allows next nav.
    assert!(gate.admit_start(3, 12, Some(a.into())));
    assert_eq!(
        apply_navigation_completion(&mut gate, 3, Some(12), false),
        Some(3)
    );
    assert!(gate.active().is_none());
    assert_eq!(gate.accept_completion(3, Some(12)), None);
    assert!(gate.admit_start(3, 13, Some(b.into())));
}
