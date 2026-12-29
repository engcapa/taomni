//! Shared validation and HTTPS client for explicitly reviewed remote
//! reads. Each feature owns its independent persisted proxy preference.
use super::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
};
use crate::proxy::route_revision::SettingsProxySnapshot;
use serde::{Deserialize, Serialize};
use std::{sync::Mutex, time::Duration};

type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.proxyUnavailable")
}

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
    pub(super) fn validate(&self) -> Result<()> {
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

    pub(super) fn resolve(&self, service: &OrchestrationService) -> Result<Route> {
        self.build(service, false)
    }

    pub(super) fn download(&self, service: &OrchestrationService) -> Result<Route> {
        self.build(service, true)
    }

    fn build(&self, service: &OrchestrationService, download: bool) -> Result<Route> {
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
            .connect_timeout(Duration::from_secs(10));
        builder = if download {
            // The receipt covers the encoded file, so transparent compression
            // has no place on this route. Bound idle reads, not the whole file.
            builder
                .no_gzip()
                .no_brotli()
                .no_deflate()
                .no_zstd()
                .read_timeout(Duration::from_secs(20))
        } else {
            builder.timeout(Duration::from_secs(110))
        };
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
        self.while_current(|| ())
    }

    pub(super) fn while_current<T>(&self, release: impl FnOnce() -> T) -> Result<T> {
        if let Some(s) = &self.settings {
            let snapshot = s.lock().map_err(|_| denied())?;
            let _lock = snapshot.lock_current().map_err(|_| denied())?;
            return Ok(release());
        }
        Ok(release())
    }
}
