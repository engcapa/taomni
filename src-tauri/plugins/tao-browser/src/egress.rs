//! Native route selection. The only direct outcomes are an explicit direct
//! identity and a known-disabled app policy. A failed lookup stays an error.
use taomni_browser_routing::portable::{Network, ProxyKind};
use taomni_egress_forwarder::{LocalProxyForwarder, Route, UpstreamProxy};

pub enum AppPolicy<'a> {
    Disabled,
    Configured(Route<'a>),
    Unavailable,
}

pub fn resolve<'a>(
    settings: &'a Network,
    app: impl FnOnce() -> AppPolicy<'a>,
) -> Result<Route<'a>, &'static str> {
    let route = match settings {
        Network::Direct => return Ok(Route::Direct),
        Network::Application => match app() {
            AppPolicy::Disabled => return Ok(Route::Direct),
            AppPolicy::Configured(proxy @ Route::Proxy { .. }) => proxy,
            _ => return Err("application-proxy-unavailable"),
        },
        Network::Reconfigure => return Err("custom-proxy-missing"),
        Network::Manual { kind, host, port } => Route::Proxy {
            kind: match kind {
                ProxyKind::Http => "http",
                ProxyKind::Socks5 => "socks5",
            },
            host,
            port: *port,
            username: "",
            password: "",
        },
    };
    UpstreamProxy::from_route(&route)
        .map_err(|e| e.detail_id())?
        .ok_or("proxy-missing")?;
    Ok(route)
}

pub enum Egress {
    Direct,
    Relay(LocalProxyForwarder),
}
impl Egress {
    pub fn start(resolved: &Route<'_>) -> Result<Self, &'static str> {
        match resolved {
            Route::Direct => Ok(Self::Direct),
            Route::Proxy { .. } => LocalProxyForwarder::start(resolved)
                .map_err(|e| e.detail_id())?
                .map(Self::Relay)
                .ok_or("proxy-unavailable"),
        }
    }
    pub fn preference(&self) -> serde_json::Value {
        match self {
            Self::Direct => serde_json::json!({"mode":"direct"}),
            Self::Relay(relay) => serde_json::json!({"mode":"fixed_servers","server":relay.url(),
                "bypass_list":"<-loopback>"}),
        }
    }
    pub fn challenge(
        &self,
        proxy: bool,
        host: &str,
        port: u16,
        scheme: &str,
        realm: &str,
    ) -> Option<(&str, &str)> {
        let Self::Relay(relay) = self else {
            return None;
        };
        let token = relay.token();
        if proxy
            && host == "127.0.0.1"
            && port == relay.addr().port()
            && scheme.eq_ignore_ascii_case("basic")
            && realm == token.realm
        {
            Some((&token.username, &token.password))
        } else {
            None
        }
    }
}
