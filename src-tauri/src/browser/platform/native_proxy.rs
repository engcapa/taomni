//! A fixed native proxy route never exports upstream credentials to a WebView.
//! Authenticated routes lease the same bounded, cancellable relay as GTK.
use super::proxy::{LocalProxyForwarder, ProxyToken};
use crate::browser::{
    model::{BrowserError, ErrorCode},
    network::ResolvedEgress,
};
use std::net::SocketAddr;
use taomni_browser_routing::proxy_endpoint::Endpoint;

fn failed(id: &str) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail(id)
}

#[derive(Debug)]
pub(super) struct Plan {
    pub key: String,
    pub endpoint: Option<Endpoint>,
    pub authenticated: bool,
}

pub(super) fn plan(route: &ResolvedEgress) -> Result<Plan, BrowserError> {
    let scope = if route.is_direct() { "direct" } else { "proxy" };
    let key = format!("{scope}:{}", route.version);
    let Some(upstream) = &route.proxy else {
        return Ok(Plan {
            key,
            endpoint: None,
            authenticated: false,
        });
    };
    let endpoint =
        Endpoint::parse(&upstream.kind, &upstream.host, upstream.port).map_err(failed)?;
    let authenticated = endpoint
        .authenticated(&upstream.username, &upstream.password)
        .map_err(failed)?;
    Ok(Plan {
        key,
        endpoint: Some(endpoint),
        authenticated,
    })
}

/// Kept in the native driver's mutex only; never a serialized snapshot.
pub(super) struct Lease {
    pub key: String,
    pub endpoint: Option<Endpoint>,
    forwarder: Option<LocalProxyForwarder>,
}
impl Lease {
    pub fn prepare(plan: Plan, route: &ResolvedEgress) -> Result<Self, BrowserError> {
        let (endpoint, forwarder) = if plan.authenticated {
            let f = super::proxy::start(route)?.ok_or_else(|| failed("proxy-route"))?;
            let addr = f.addr();
            let endpoint =
                Endpoint::parse("http", &addr.ip().to_string(), addr.port()).map_err(failed)?;
            (Some(endpoint), Some(f))
        } else {
            (plan.endpoint, None)
        };
        Ok(Self {
            key: plan.key,
            endpoint,
            forwarder,
        })
    }
    /// OS configuration may outlive its last view. Reusing the same logical
    /// route after blocking must not resurrect an environment pointing to a
    /// retired listener. The realm is public, never either half of the token.
    pub fn installation_key(&self) -> String {
        self.local()
            .map(|(_, t)| format!("{}:{}", self.key, t.realm))
            .unwrap_or_else(|| self.key.clone())
    }
    pub fn local(&self) -> Option<(SocketAddr, &ProxyToken)> {
        self.forwarder.as_ref().map(|f| (f.addr(), f.token()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::network::EgressMode;
    #[test]
    fn only_authenticated_routes_hold_a_cancellable_local_lease() {
        let r = ResolvedEgress {
            mode: EgressMode::Custom,
            label: "custom".into(),
            version: "fixture".into(),
            proxy: Some(crate::proxy::ResolvedProxy {
                kind: "http".into(),
                host: "example.test".into(),
                port: 80,
                username: "fixture-user".into(),
                password: "fixture-value".into(),
            }),
        };
        assert!(!format!("{:?}", r.proxy).contains("fixture-value"));
        let upstream =
            taomni_egress_forwarder::UpstreamProxy::from_route(&super::super::proxy::route(&r))
                .unwrap()
                .unwrap();
        assert!(!format!("{upstream:?}").contains("fixture-user"));
        let p = plan(&r).unwrap();
        assert!(p.authenticated);
        let lease = Lease::prepare(p, &r).unwrap();
        assert_eq!(lease.key, "proxy:fixture");
        let (addr, token) = lease.local().unwrap();
        assert!(addr.ip().is_loopback());
        assert_eq!(
            lease.endpoint.as_ref().unwrap().url(),
            format!("http://{addr}")
        );
        assert_ne!(token.username, "fixture-user");
        assert_ne!(token.password, "fixture-value");
        assert!(!format!("{token:?}").contains(&token.password));
        let installed = lease.installation_key();
        drop(lease);
        assert!(
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(1)).is_err()
        );
        let successor = Lease::prepare(plan(&r).unwrap(), &r).unwrap();
        assert_eq!(successor.key, "proxy:fixture");
        assert_ne!(successor.installation_key(), installed);
        drop(successor);
        let r = ResolvedEgress::direct(EgressMode::None);
        let direct = Lease::prepare(plan(&r).unwrap(), &r).unwrap();
        assert!(direct.endpoint.is_none() && direct.local().is_none());
    }
}
