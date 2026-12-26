//! Shared strict-proxy HTTP(S) helpers. Markdown images and local HTML
//! previews never let a WebView connect directly; the HTML preview transport
//! lives in `browser::local::transport` and reuses these builders.
use crate::proxy::{AppProxyConfig, ResolvedProxy};
use crate::state::AppState;
use std::time::Duration;

pub(crate) fn resolve_proxy(
    state: &AppState,
    mode: &str,
    custom: Option<AppProxyConfig>,
) -> Result<Option<ResolvedProxy>, String> {
    let config = match mode {
        "none" => return Ok(None),
        "app" => AppProxyConfig::load_strict(&crate::proxy::default_app_proxy_path())?,
        "custom" => AppProxyConfig {
            enabled: true,
            ..custom.ok_or("Custom preview proxy is required")?
        },
        _ => return Err("Unknown preview proxy mode".into()),
    };
    let db = state
        .core
        .db
        .lock()
        .map_err(|_| "Proxy session database is unavailable")?;
    crate::proxy::resolve_strict_with_db(&config, Some(&db), Some(&state.core.vault))
}

/// Build a reqwest client that never consults environment/system proxies and
/// never forwards cookies, referrers or browser credentials.
pub(crate) fn resource_client(
    proxy: Option<&ResolvedProxy>,
    redirects: reqwest::redirect::Policy,
) -> Result<reqwest::Client, String> {
    resource_builder(proxy, redirects)?
        .build()
        .map_err(|_| "permission: Cannot initialize preview network client".into())
}

pub(crate) fn resource_builder(
    proxy: Option<&ResolvedProxy>,
    redirects: reqwest::redirect::Policy,
) -> Result<reqwest::ClientBuilder, String> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .referer(false)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(redirects);
    if let Some(proxy) = proxy {
        let endpoint = proxy.to_url();
        let endpoint = if proxy.kind == "socks5" {
            endpoint.replacen("socks5://", "socks5h://", 1)
        } else {
            endpoint
        };
        builder = builder.proxy(
            reqwest::Proxy::all(&endpoint).map_err(|_| "permission: Invalid preview proxy")?,
        );
    }
    Ok(builder)
}

/// Only credentialless HTTP(S) resource URLs are accepted. Application-internal
/// origins and this process's own loopback capability listener are rejected.
pub(crate) fn validate_url(value: &str) -> Result<url::Url, String> {
    let mut url = url::Url::parse(value).map_err(|_| "permission: Invalid network URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || super::loopback::is_own_url(&url)
        || url.host_str().is_some_and(|host| {
            matches!(
                host,
                "ipc.localhost"
                    | "tauri.localhost"
                    | "asset.localhost"
                    | "taomni.localhost"
                    | "taomni-plugin.localhost"
                    | "taomni-preview.localhost"
                    | "wry.localhost"
                    | "plugin.localhost"
            )
        })
    {
        return Err("permission: Only credentialless HTTP(S) resource URLs are allowed".into());
    }
    url.set_fragment(None);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::validate_url;

    #[test]
    fn resource_urls_reject_credentials_internal_origins_and_own_loopback() {
        for rejected in [
            "file:///etc/passwd",
            "ipc://localhost/x",
            "http://user:pass@example.com/x",
            "http://ipc.localhost/x",
            "http://tauri.localhost/x",
            "http://asset.localhost/x",
            "http://taomni-preview.localhost/x",
            "http://taomni.localhost/x",
            "http://taomni-plugin.localhost/x",
            "http://wry.localhost/x",
            "http://plugin.localhost/x",
            "https://example.com/with-fragment#gone-ok",
        ] {
            if rejected.ends_with("#gone-ok") {
                let url = validate_url(rejected).unwrap();
                assert!(url.fragment().is_none());
            } else {
                assert!(validate_url(rejected).is_err(), "{rejected}");
            }
        }
        assert!(validate_url("http://127.0.0.1:9/ok").is_ok());
        let own = url::Url::parse(crate::viewer::loopback::origin()).unwrap();
        assert!(validate_url(&format!("{own}secret")).is_err());
    }
}
