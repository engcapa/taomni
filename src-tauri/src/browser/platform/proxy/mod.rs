//! Transitional adapter from the Core Browser's resolved route and error type
//! to the engine-independent forwarding library. No forwarding logic here.
use crate::browser::{
    model::{BrowserError, ErrorCode},
    network::ResolvedEgress,
};
pub use taomni_egress_forwarder::{BlockedForwarder, LocalProxyForwarder, ProxyToken};
use taomni_egress_forwarder::{ForwardError, Route};

pub(super) fn route(resolved: &ResolvedEgress) -> Route<'_> {
    match &resolved.proxy {
        None => Route::Direct,
        Some(proxy) => Route::Proxy {
            kind: &proxy.kind,
            host: &proxy.host,
            port: proxy.port,
            username: &proxy.username,
            password: &proxy.password,
        },
    }
}

fn browser_error(error: ForwardError) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail(error.detail_id())
}

pub(super) fn start(
    resolved: &ResolvedEgress,
) -> Result<Option<LocalProxyForwarder>, BrowserError> {
    LocalProxyForwarder::start(&route(resolved)).map_err(browser_error)
}

#[cfg(target_os = "linux")]
pub(super) fn start_blocked() -> Result<BlockedForwarder, BrowserError> {
    BlockedForwarder::start().map_err(browser_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::network::EgressMode;
    #[test]
    fn forwarder_errors_preserve_legacy_redacted_retryable_envelope() {
        let mut resolved = ResolvedEgress::direct(EgressMode::None);
        resolved.proxy = Some(crate::proxy::ResolvedProxy {
            kind: "invalid".into(),
            host: "example.test".into(),
            port: 80,
            username: "fixture-user".into(),
            password: "fixture-value".into(),
        });
        let error = start(&resolved)
            .err()
            .expect("invalid route must fail closed");
        assert_eq!(error.code, ErrorCode::ProxyFailed);
        assert!(error.retryable);
        assert!(error.message.is_none());
        assert!(error.detail_id.as_deref().unwrap().starts_with("proxy-"));
    }
}
