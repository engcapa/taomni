//! Model routes are independent of pricing and download routes. Only a
//! non-credentialed custom URL may be saved in the orchestration database.
use super::{OrchestrationService, Result, denied};
use crate::{
    orchestration::{scheduler::store_err, store::OrchestrationStore},
    proxy::route_revision::SettingsProxySnapshot,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{sync::Mutex, time::Duration};

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Choice {
    #[default]
    Settings,
    Custom {
        url: String,
    },
    Direct,
}

impl Choice {
    pub(super) fn saved(store: &OrchestrationStore) -> Result<Self> {
        let raw: Option<String> = store
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key='model.route.v1'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("read model proxy", e))?;
        let route: Self = raw
            .map(|v| serde_json::from_str(&v).map_err(|_| denied()))
            .transpose()?
            .unwrap_or_default();
        route.validate()?;
        Ok(route)
    }
    fn validate(&self) -> Result<()> {
        if let Self::Custom { url } = self {
            let parsed = reqwest::Url::parse(url).map_err(|_| denied())?;
            if url.len() > 512
                || url
                    .bytes()
                    .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
                || url.contains(['@', '\\'])
                || !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
                || parsed.host_str().is_none()
                || parsed.port_or_known_default().is_none_or(|p| p == 0)
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.fragment().is_some()
                || parsed.query().is_some()
                || !matches!(parsed.path(), "/" | "")
            {
                return Err(denied());
            }
            reqwest::Proxy::all(url).map_err(|_| denied())?;
        }
        Ok(())
    }

    pub(super) fn save(&self, store: &OrchestrationStore, now: i64) -> Result<()> {
        self.validate()?;
        store.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES('model.route.v1',?1,?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![serde_json::to_string(self).map_err(|_|denied())?,now]
        ).map_err(|e|store_err("save model proxy",e))?;
        Ok(())
    }

    pub(super) fn resolve(&self, service: &OrchestrationService) -> Result<Route> {
        self.validate()?;
        let mut settings = None;
        let proxy = match self {
            Self::Direct => None,
            Self::Custom { url } => Some(url.to_owned()),
            Self::Settings => {
                let host = service.live_reads.as_ref().ok_or_else(denied)?;
                let snapshot = SettingsProxySnapshot::capture(
                    host.settings_proxy_path.clone(),
                    host.proxy_db.clone(),
                    host.vault.clone(),
                )
                .map_err(|_| denied())?;
                let url = snapshot.resolved_url();
                settings = Some(Mutex::new(snapshot));
                url
            }
        };
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(110));
        if let Some(proxy) = proxy {
            builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| denied())?);
        }
        Ok(Route {
            client: builder.build().map_err(|_| denied())?,
            settings,
            choice: self.clone(),
        })
    }
}

pub(super) struct Route {
    pub client: reqwest::Client,
    settings: Option<Mutex<SettingsProxySnapshot>>,
    pub choice: Choice,
}

impl Route {
    pub(super) fn check(&self) -> Result<()> {
        if let Some(s) = &self.settings {
            let snapshot = s.lock().map_err(|_| denied())?;
            let _lock = snapshot.lock_current().map_err(|_| denied())?;
        }
        Ok(())
    }
}
