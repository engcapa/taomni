//! Use the desktop's proxy policy and TCP handshake implementations.
//! Explicit direct bypasses proxy discovery. Failures never change routes.
use super::{OrchestrationService, OrchestrationStore, Result, catalog::Source, unavailable};
use crate::{
    proxy::route_revision::SettingsProxySnapshot,
    terminal::network::{NetworkSettings, establish_transport},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Choice {
    Settings {},
    Direct {},
    Custom { url: String },
}

impl Default for Choice {
    fn default() -> Self {
        Self::Settings {}
    }
}

fn parse(raw: &str, settings: bool) -> Result<NetworkSettings> {
    if raw.len() > 2048
        || raw.contains('\\')
        || raw
            .bytes()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err(unavailable());
    }
    if !settings {
        let (scheme, authority) = raw.split_once("://").ok_or_else(unavailable)?;
        let address = authority.strip_suffix('/').unwrap_or(authority);
        if !matches!(scheme, "http" | "socks5" | "socks5h")
            || !address
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
            || address.ends_with(':')
        {
            return Err(unavailable());
        }
        let (name, port) = if address.starts_with('[') {
            let (v, rest) = address.split_once(']').ok_or_else(unavailable)?;
            if v[1..].parse::<std::net::Ipv6Addr>().is_err() {
                return Err(unavailable());
            }
            (
                &v[1..],
                if rest.is_empty() {
                    None
                } else {
                    Some(rest.strip_prefix(':').ok_or_else(unavailable)?)
                },
            )
        } else if let Some((name, p)) = address.split_once(':') {
            (name, Some(p))
        } else {
            (address, None)
        };
        if !super::catalog::host(name)
            || port.is_some_and(|p| p.len() > 5 || p.parse::<u16>().is_err())
        {
            return Err(unavailable());
        }
    }
    let url = url::Url::parse(raw).map_err(|_| unavailable())?;
    if !raw.contains("://")
        || url.fragment().is_some()
        || url.query().is_some()
        || !matches!(url.path(), "" | "/")
        || (!settings && (raw.contains('@') || raw.len() > 512))
    {
        return Err(unavailable());
    }
    let kind = match url.scheme() {
        "http" => "http",
        "socks5" | "socks5h" => "socks5",
        _ => return Err(unavailable()),
    };
    let field = |v: &str| -> Result<String> {
        let decoded = urlencoding::decode(v).map_err(|_| unavailable())?;
        if decoded.len() > 255 || decoded.chars().any(char::is_control) {
            return Err(unavailable());
        }
        Ok(decoded.into_owned())
    };
    let host = match url.host().ok_or_else(unavailable)? {
        url::Host::Ipv6(v) => v.to_string(),
        value => value.to_string(),
    };
    if host.contains(['/', '%', '@', '#', '?']) || host.is_empty() {
        return Err(unavailable());
    }
    Ok(NetworkSettings {
        tcp_nodelay: true,
        ip_version: "auto".into(),
        proxy_kind: kind.into(),
        proxy_host: host,
        proxy_port: url
            .port_or_known_default()
            .filter(|p| *p != 0)
            .ok_or_else(unavailable)?,
        proxy_user: field(url.username())?,
        proxy_pass: field(url.password().unwrap_or_default())?,
        ..Default::default()
    })
}

fn key(endpoint: &str) -> Result<&'static str> {
    match endpoint {
        super::COMMAND => Ok("worker.session.route.v1"),
        super::REMOTE => Ok("worker.ssh.route.v1"),
        super::STORAGE => Ok("worker.storage.route.v1"),
        _ => Err(unavailable()),
    }
}

impl Choice {
    #[cfg(test)]
    pub(super) fn saved(store: &OrchestrationStore) -> Result<Self> {
        Self::saved_for(store, super::COMMAND)
    }
    pub(super) fn saved_for(store: &OrchestrationStore, endpoint: &str) -> Result<Self> {
        let raw: Option<String> = store
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1",
                [key(endpoint)?],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| unavailable())?;
        let choice: Self = raw
            .map(|v| serde_json::from_str(&v).map_err(|_| unavailable()))
            .transpose()?
            .unwrap_or_default();
        if let Self::Custom { url } = &choice {
            parse(url, false)?;
        }
        Ok(choice)
    }
    #[cfg(test)]
    pub(super) fn save(&self, store: &OrchestrationStore, now: i64) -> Result<()> {
        self.save_for(store, super::COMMAND, now)
    }
    pub(super) fn save_for(
        &self,
        store: &OrchestrationStore,
        endpoint: &str,
        now: i64,
    ) -> Result<()> {
        if let Self::Custom { url } = self {
            parse(url, false)?;
        }
        store.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?3,?1,?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![serde_json::to_string(self).map_err(|_|unavailable())?,now,key(endpoint)?]
        ).map_err(|_|unavailable())?;
        Ok(())
    }
    pub(super) fn resolve(self, service: &OrchestrationService) -> Result<Route> {
        let mut snapshot = None;
        let network = match &self {
            Self::Direct {} => None,
            Self::Custom { url } => Some(parse(url, false)?),
            Self::Settings {} => {
                let host = service.live_reads.as_ref().ok_or_else(unavailable)?;
                let route = SettingsProxySnapshot::capture(
                    host.settings_proxy_path.clone(),
                    host.proxy_db.clone(),
                    host.vault.clone(),
                )
                .map_err(|_| unavailable())?;
                let network = route
                    .resolved_url()
                    .map(|v| parse(&Zeroizing::new(v), true))
                    .transpose()?;
                snapshot = Some(Mutex::new(route));
                network
            }
        };
        Ok(Route {
            choice: self,
            network,
            snapshot,
        })
    }
}

pub(super) struct Route {
    pub choice: Choice,
    network: Option<NetworkSettings>,
    snapshot: Option<Mutex<SettingsProxySnapshot>>,
}

impl Route {
    pub(super) fn check(&self) -> Result<()> {
        if let Some(snapshot) = &self.snapshot {
            let current = snapshot.lock().map_err(|_| unavailable())?;
            let _gate = current.lock_current().map_err(|_| unavailable())?;
        }
        Ok(())
    }
    pub(super) fn while_current<T>(
        &self,
        source: &Source,
        action: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if let Some(snapshot) = &self.snapshot {
            source.check()?;
            let current = snapshot.lock().map_err(|_| unavailable())?;
            let _gate = current
                .lock_with_sources(&source.secret, &source.session)
                .map_err(|_| unavailable())?;
            action()
        } else {
            source.while_current(action)
        }
    }
    pub(super) async fn connect(
        &self,
        target: &super::catalog::Target,
    ) -> Result<tokio::net::TcpStream> {
        establish_transport(&target.host, target.port, self.network.as_ref())
            .await
            .map_err(|_| unavailable())
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        if let Some(n) = &mut self.network {
            n.proxy_pass.zeroize();
            n.proxy_user.zeroize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r129_database_proxy_has_its_own_non_secret_persistence_and_never_falls_back() {
        let db = OrchestrationStore::open_in_memory("g").unwrap();
        assert!(matches!(Choice::saved(&db).unwrap(), Choice::Settings {}));
        let custom = Choice::Custom {
            url: "socks5h://localhost:1000".into(),
        };
        custom.save(&db, 43).unwrap();
        assert!(Choice::saved(&db).unwrap() == custom);
        let n = parse("http://user:p%2Fss@proxy:123", true).unwrap();
        assert_eq!(n.proxy_pass, "p/ss");
        for bad in [
            "http://user:key@proxy",
            "file://host",
            "http://host/path",
            "http://host/path/..",
            "http:////host",
            "http://host:",
            "http://127.1",
            "http://%61",
            "socks5://host:0",
            "http://host/?q=1",
            "http://host/#secret",
            "http://host\\.",
            "socks4://proxy:1",
            "http://",
        ] {
            assert!(
                Choice::Custom { url: bad.into() }.save(&db, 45).is_err(),
                "{bad}"
            );
        }
        assert!(Choice::saved(&db).unwrap() == custom);
        Choice::Direct {}.save(&db, 46).unwrap();
        assert!(matches!(Choice::saved(&db).unwrap(), Choice::Direct {}));
    }
}
