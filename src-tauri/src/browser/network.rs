//! Browser egress resolution (design §6.2).
//!
//! One neutral route resolver for the native engine and the managed download
//! client. It always delegates credential and session resolution to
//! [`crate::proxy::resolve_strict_with_db`], and it never falls back to a
//! direct connection when an explicit route cannot be established.

use super::model::{BrowserError, ErrorCode};
use crate::proxy::{AppProxyConfig, ResolvedProxy};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Declared route modes stored in `browser_preferences.network`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressMode {
    /// Follow the application proxy setting.
    App,
    /// Use the browser-specific proxy configuration.
    Custom,
    /// Bypass system and environment proxies.
    None,
}

impl EgressMode {
    pub fn parse(raw: &str) -> Result<Self, BrowserError> {
        match raw {
            "app" => Ok(Self::App),
            "custom" => Ok(Self::Custom),
            "none" => Ok(Self::None),
            _ => Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-mode")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Custom => "custom",
            Self::None => "none",
        }
    }
}

/// A resolved egress: `None` proxy means explicit direct mode.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedEgress {
    pub mode: EgressMode,
    pub proxy: Option<ResolvedProxy>,
    /// Safe description for UI and task logs; never includes credentials.
    pub label: String,
    /// Stable, non-secret route fingerprint used to detect route changes.
    pub version: String,
}

impl ResolvedEgress {
    pub fn direct(mode: EgressMode) -> Self {
        Self {
            mode,
            proxy: None,
            label: "direct".into(),
            version: "direct".into(),
        }
    }

    pub fn is_direct(&self) -> bool {
        self.proxy.is_none()
    }
}

fn proxy_failure(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail(detail)
}

/// Map strict resolver error text to a safe detail id (never exposes URLs or
/// native errors in UI copy).
fn map_resolve_error(error: &str) -> BrowserError {
    let lowered = error.to_ascii_lowercase();
    let detail = if lowered.contains("password")
        || lowered.contains("vault")
        || lowered.contains("credential")
    {
        "vault-password"
    } else if lowered.contains("session") {
        "proxy-session"
    } else if lowered.contains("configuration") || lowered.contains("mode is invalid") {
        "proxy-config"
    } else if lowered.contains("host") || lowered.contains("port") || lowered.contains("kind") {
        "proxy-endpoint"
    } else {
        "proxy-resolve"
    };
    proxy_failure(detail)
}

/// Validate custom proxy fields at save time. Incomplete fields are allowed to
/// be saved so an editor can be finished later; unknown kinds and plaintext
/// passwords are rejected immediately.
pub fn validate_custom_config(config: &AppProxyConfig) -> Result<(), BrowserError> {
    if !config.password_ref.is_empty() && !config.password_ref.starts_with("vault:") {
        return Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail("proxy-password-ref"));
    }
    if !matches!(config.mode.as_str(), "manual" | "session") {
        return Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("proxy-mode"));
    }
    if !matches!(config.kind.as_str(), "http" | "socks5") {
        return Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("proxy-kind"));
    }
    if config.mode == "manual" && config.port == 0 {
        return Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("proxy-port"));
    }
    if config.mode == "manual" && config.host.contains(char::is_whitespace) {
        return Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("proxy-host"));
    }
    Ok(())
}

/// Resolve a route for the current browser preferences.
///
/// `app_proxy_path` is `proxy::default_app_proxy_path()` in production and an
/// explicit path in tests. `db` and `vault` are used for saved proxy sessions
/// and `vault:<id>` password references.
pub fn resolve_egress(
    mode: EgressMode,
    custom: &AppProxyConfig,
    app_proxy_path: &Path,
    db: Option<&rusqlite::Connection>,
    vault: Option<&crate::vault::Vault>,
) -> Result<ResolvedEgress, BrowserError> {
    let proxy = match mode {
        EgressMode::None => None,
        EgressMode::App => {
            let config = AppProxyConfig::load_strict(&app_proxy_path.to_path_buf())
                .map_err(|_| proxy_failure("app-proxy-config"))?;
            if !config.enabled {
                None
            } else {
                crate::proxy::resolve_strict_with_db(&config, db, vault)
                    .map_err(|error| map_resolve_error(&error))?
            }
        }
        EgressMode::Custom => {
            let mut config = custom.clone();
            config.enabled = true;
            validate_custom_config(&config)?;
            if config.mode == "manual" && config.host.trim().is_empty() {
                return Err(proxy_failure("proxy-host"));
            }
            if config.port == 0 {
                return Err(proxy_failure("proxy-port"));
            }
            crate::proxy::resolve_strict_with_db(&config, db, vault)
                .map_err(|error| map_resolve_error(&error))?
        }
    };
    Ok(describe_egress(mode, proxy))
}

fn describe_egress(mode: EgressMode, proxy: Option<ResolvedProxy>) -> ResolvedEgress {
    let Some(proxy) = proxy else {
        return ResolvedEgress::direct(mode);
    };
    let kind = if proxy.kind == "socks5" {
        "socks5"
    } else {
        "http"
    };
    let label = format!("{}://{}:{}", kind, proxy.host, proxy.port);
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(b":");
    hasher.update(proxy.host.as_bytes());
    hasher.update(b":");
    hasher.update(proxy.port.to_string().as_bytes());
    hasher.update(b":");
    hasher.update(proxy.username.as_bytes());
    hasher.update(b":");
    hasher.update(proxy.password.as_bytes());
    let digest = hasher.finalize();
    let version = format!("{}-{}", mode.as_str(), hex::encode(&digest[..8]));
    ResolvedEgress {
        mode,
        proxy: Some(proxy),
        label,
        version,
    }
}

/// Apply a resolved route to a reqwest builder. Direct mode explicitly turns
/// off reqwest's automatic system/environment proxy detection.
pub fn apply_to_builder(
    builder: reqwest::ClientBuilder,
    route: &ResolvedEgress,
) -> Result<reqwest::ClientBuilder, BrowserError> {
    let builder = builder.no_proxy();
    match &route.proxy {
        None => Ok(builder),
        Some(proxy) => {
            let endpoint = if proxy.kind == "socks5" {
                proxy.to_url().replacen("socks5://", "socks5h://", 1)
            } else {
                proxy.to_url()
            };
            let reqwest_proxy =
                reqwest::Proxy::all(&endpoint).map_err(|_| proxy_failure("proxy-url"))?;
            Ok(builder.proxy(reqwest_proxy))
        }
    }
}

/// Resolve the browser route label/version for an explicit selection stored in
/// preferences, without exposing credentials.
pub fn route_label(route: &ResolvedEgress) -> String {
    route.label.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_paths() -> (tempfile::TempDir, std::path::PathBuf, crate::vault::Vault) {
        let dir = tempfile::tempdir().unwrap();
        let app_proxy = dir.path().join("proxy.json");
        let vault = crate::vault::Vault::open(&dir.path().join("vault.db")).unwrap();
        (dir, app_proxy, vault)
    }

    #[test]
    fn direct_mode_never_uses_environment_proxy_and_has_stable_version() {
        let (_dir, path, vault) = temp_paths();
        let route = resolve_egress(
            EgressMode::None,
            &AppProxyConfig::default(),
            &path,
            None,
            Some(&vault),
        )
        .unwrap();
        assert!(route.is_direct());
        assert_eq!(route.version, "direct");
        assert_eq!(route.label, "direct");
    }

    #[test]
    fn app_mode_follows_application_proxy_and_respects_disable() {
        let (_dir, path, vault) = temp_paths();
        let route = resolve_egress(
            EgressMode::App,
            &AppProxyConfig::default(),
            &path,
            None,
            Some(&vault),
        )
        .unwrap();
        assert!(route.is_direct());

        let config = AppProxyConfig {
            enabled: true,
            mode: "manual".into(),
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 8888,
            ..Default::default()
        };
        config.save(&path).unwrap();
        let route = resolve_egress(
            EgressMode::App,
            &AppProxyConfig::default(),
            &path,
            None,
            Some(&vault),
        )
        .unwrap();
        assert_eq!(route.proxy.as_ref().unwrap().port, 8888);
        assert_eq!(route.label, "http://127.0.0.1:8888");
        assert!(route.version.starts_with("app-"));
        assert!(!route.version.contains("127.0.0.1"));
    }

    #[test]
    fn custom_mode_uses_custom_fields_even_when_enabled_is_false() {
        let (_dir, path, vault) = temp_paths();
        let mut custom = AppProxyConfig {
            enabled: false,
            mode: "manual".into(),
            kind: "socks5".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            ..Default::default()
        };
        let route = resolve_egress(EgressMode::Custom, &custom, &path, None, Some(&vault)).unwrap();
        let proxy = route.proxy.as_ref().unwrap();
        assert_eq!(proxy.kind, "socks5");
        assert_eq!(proxy.port, 1080);
        assert!(route.version.starts_with("custom-"));

        custom.host.clear();
        let error =
            resolve_egress(EgressMode::Custom, &custom, &path, None, Some(&vault)).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyFailed);
        assert_eq!(error.detail_id.as_deref(), Some("proxy-host"));
    }

    #[test]
    fn invalid_application_proxy_config_fails_closed_as_proxy_failed() {
        let (_dir, path, vault) = temp_paths();
        fs::write(&path, "not json").unwrap();
        let error = resolve_egress(
            EgressMode::App,
            &AppProxyConfig::default(),
            &path,
            None,
            Some(&vault),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyFailed);
        assert_eq!(error.detail_id.as_deref(), Some("app-proxy-config"));
        assert!(error.retryable);
    }

    #[test]
    fn missing_vault_password_fails_closed_instead_of_going_direct() {
        let (_dir, path, vault) = temp_paths();
        let custom = AppProxyConfig {
            enabled: true,
            mode: "manual".into(),
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 3128,
            username: "user".into(),
            password_ref: "vault:missing".into(),
            ..Default::default()
        };
        let error =
            resolve_egress(EgressMode::Custom, &custom, &path, None, Some(&vault)).unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyFailed);
        assert_eq!(error.detail_id.as_deref(), Some("vault-password"));
    }

    #[test]
    fn custom_config_rejects_plaintext_password_and_invalid_endpoint() {
        let mut config = AppProxyConfig {
            enabled: true,
            mode: "manual".into(),
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 3128,
            password_ref: "plain-secret".into(),
            ..Default::default()
        };
        assert_eq!(
            validate_custom_config(&config).unwrap_err().code,
            ErrorCode::PolicyDenied
        );
        config.password_ref.clear();
        config.port = 0;
        assert_eq!(
            validate_custom_config(&config)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("proxy-port")
        );
        config.port = 3128;
        config.kind = "ftp".into();
        assert_eq!(
            validate_custom_config(&config)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("proxy-kind")
        );
        config.kind = "http".into();
        config.host = "bad host".into();
        assert_eq!(
            validate_custom_config(&config)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("proxy-host")
        );
    }

    #[test]
    fn valid_custom_proxy_lets_browser_use_independent_settings() {
        let _ = EgressMode::parse("app").unwrap();
        assert!(EgressMode::parse("bogus").is_err());
        let route = describe_egress(
            EgressMode::Custom,
            Some(ResolvedProxy {
                kind: "http".into(),
                host: "proxy.example".into(),
                port: 8080,
                username: "u".into(),
                password: "secret".into(),
            }),
        );
        assert_eq!(route.label, "http://proxy.example:8080");
        assert!(!route.version.contains("secret"));
        assert!(!route.version.contains("u:"));
        let _ = apply_to_builder(reqwest::Client::builder(), &route).unwrap();
    }
}
