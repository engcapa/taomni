//! Application-level outbound proxy.
//!
//! A single global proxy the app can route its own network traffic through —
//! distinct from the per-session proxy in `terminal::network`. The config is
//! persisted to `~/.config/taomni/proxy.json` and can either point at a saved
//! `SessionType::Proxy` session (`mode == "session"`) or carry its own manual
//! fields (`mode == "manual"`).
//!
//! [`resolve_default`] is the single reuse entry point: it loads the config,
//! resolves the proxy (looking up the referenced session and decrypting the
//! vault-stored password as needed) and hands back a [`ResolvedProxy`]. Other
//! outbound modules (updater, LLM, search, model downloader, …) build their
//! HTTP client with [`ResolvedProxy::to_url`] and an explicit route
//! rather than re-implementing proxy plumbing.

mod application_change;
pub(crate) mod editor;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::State;

use crate::state::AppState;
use crate::vault::Vault;

pub(crate) mod route_revision;

fn default_mode() -> String {
    "manual".into()
}
fn default_kind() -> String {
    "http".into()
}
fn default_port() -> u16 {
    3128
}

/// Persisted application-proxy configuration (`~/.config/taomni/proxy.json`).
/// Field names are snake_case to match the `ai.json` convention; the frontend
/// `AppProxyConfig` interface mirrors these keys verbatim.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppProxyConfig {
    /// Master switch. When false the app makes direct connections.
    #[serde(default)]
    pub enabled: bool,
    /// "session" — use the proxy session referenced by `session_id`.
    /// "manual"  — use the `kind`/`host`/`port`/`username`/`password_ref` below.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Saved `SessionType::Proxy` session id, used when `mode == "session"`.
    #[serde(default)]
    pub session_id: String,
    /// "http" | "socks5" (manual mode).
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    /// `vault:<id>` reference to the manual password. Never plaintext: the
    /// frontend stores the secret in the vault and keeps only the ref here.
    #[serde(default)]
    pub password_ref: String,
}

impl Default for AppProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: default_mode(),
            session_id: String::new(),
            kind: default_kind(),
            host: String::new(),
            port: default_port(),
            username: String::new(),
            password_ref: String::new(),
        }
    }
}

impl AppProxyConfig {
    /// Missing configuration means disabled; unreadable/invalid configuration is an error.
    pub fn load_strict(path: &PathBuf) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "Application proxy configuration is invalid".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err("Application proxy configuration could not be read".into()),
        }
    }

    pub fn save(&self, path: &PathBuf) -> std::io::Result<()> {
        route_revision::with_config_write(path, || application_change::save_atomically(path, self))
    }
}

pub fn default_app_proxy_path() -> PathBuf {
    crate::resolved_config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("taomni")
        .join("proxy.json")
}

/// A fully-resolved proxy ready to drive an HTTP client: scheme + endpoint +
/// already-decrypted credentials. This is the shape every consuming module
/// works with, so none of them need to know about config files, sessions, or
/// the vault.
#[derive(Clone, PartialEq)]
pub struct ResolvedProxy {
    /// "http" | "socks5".
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Plaintext password (already resolved from the vault); empty = no auth.
    pub password: String,
}

impl std::fmt::Debug for ResolvedProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ResolvedProxy([redacted])")
    }
}

impl ResolvedProxy {
    /// Build a proxy URL string (`http://user:pass@host:port` /
    /// `socks5://...`). Credentials are percent-encoded. This format is what
    /// `reqwest::Proxy::all` and `tauri-plugin-updater`'s `proxy` option both
    /// accept.
    pub fn to_url(&self) -> String {
        let scheme = if self.kind == "socks5" {
            "socks5"
        } else {
            "http"
        };
        let auth = if self.username.is_empty() {
            String::new()
        } else {
            format!(
                "{}:{}@",
                urlencoding::encode(&self.username),
                urlencoding::encode(&self.password),
            )
        };
        format!("{}://{}{}:{}", scheme, auth, self.host, self.port)
    }
}

/// Resolve the application route without silently degrading invalid storage,
/// missing sessions or inaccessible credentials to a direct connection.
pub fn resolve_default(state: &AppState) -> Result<Option<ResolvedProxy>, String> {
    let config = AppProxyConfig::load_strict(&default_app_proxy_path())?;
    resolve(state, &config)
}

/// Only an explicitly disabled configuration can resolve to direct mode.
/// Manual and direct selections do not require a session database.
pub fn resolve(state: &AppState, config: &AppProxyConfig) -> Result<Option<ResolvedProxy>, String> {
    if config.enabled && config.mode == "session" {
        return resolve_session_proxy(state, &config.session_id);
    }
    resolve_strict_with_db(config, None, Some(&state.core.vault))
}

/// Resolve a saved `SessionType::Proxy` session into a concrete proxy. This is
/// reused by features such as Codex bridge profiles that need the same proxy
/// session semantics as the global Application Proxy setting.
pub fn resolve_session_proxy(
    state: &AppState,
    session_id: &str,
) -> Result<Option<ResolvedProxy>, String> {
    let id = session_id.trim();
    if id.is_empty() {
        return Err("Proxy session is required".into());
    }
    let db = state
        .core
        .db
        .lock()
        .map_err(|_| "session database is unavailable".to_string())?;
    resolve_session_proxy_with_db(&db, &state.core.vault, id)
}

/// Resolve a saved `SessionType::Proxy` using explicit database/vault handles.
/// This lets startup-time components build outbound clients before `AppState`
/// itself exists.
pub fn resolve_session_proxy_with_db(
    db: &rusqlite::Connection,
    vault: &Vault,
    session_id: &str,
) -> Result<Option<ResolvedProxy>, String> {
    let config = AppProxyConfig {
        enabled: true,
        mode: "session".into(),
        session_id: session_id.to_owned(),
        ..Default::default()
    };
    resolve_strict_with_db(&config, Some(db), Some(vault))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionOptions {
    #[serde(default = "default_kind")]
    proxy_kind: String,
    #[serde(default)]
    password_ref: String,
}

pub(crate) fn session_proxy_config(
    db: &rusqlite::Connection,
    id: &str,
) -> Result<AppProxyConfig, String> {
    let session = crate::session::db::get_session(db, id).map_err(|_| "Proxy session not found")?;
    if session.session_type != crate::session::models::SessionType::Proxy {
        return Err("Invalid proxy session type".into());
    }
    let opts: SessionOptions = serde_json::from_str(&session.options_json)
        .map_err(|_| "Invalid proxy session configuration")?;
    Ok(AppProxyConfig {
        enabled: true,
        kind: opts.proxy_kind,
        host: session.host,
        port: session.port,
        username: session.username.unwrap_or_default(),
        password_ref: opts.password_ref,
        ..Default::default()
    })
}

/// Resolve Settings-format proxies without falling back on invalid settings or unavailable secrets.
/// Explicit handles also support clients constructed before AppState exists.
pub fn resolve_strict_with_db(
    config: &AppProxyConfig,
    db: Option<&rusqlite::Connection>,
    vault: Option<&Vault>,
) -> Result<Option<ResolvedProxy>, String> {
    if !config.enabled {
        return Ok(None);
    }
    let session_config;
    let config = match config.mode.as_str() {
        "manual" => config,
        "session" => {
            if config.session_id.trim().is_empty() {
                return Err("Proxy session is required".into());
            }
            session_config = session_proxy_config(
                db.ok_or("Proxy session database is unavailable")?,
                config.session_id.trim(),
            )?;
            &session_config
        }
        _ => return Err("Proxy mode is invalid".into()),
    };
    if editor::safe_host(&config.host).is_none_or(|host| host.is_empty())
        || config.port == 0
        || !matches!(config.kind.as_str(), "http" | "socks5")
    {
        return Err("Proxy host, port or kind is invalid".into());
    }
    let password = if config.password_ref.is_empty() {
        String::new()
    } else {
        let vault = vault.ok_or("Proxy password vault is unavailable")?;
        match vault.resolve(&config.password_ref).map_err(
            |_| "Proxy password could not be resolved; unlock the vault and check the credential",
        )? {
            Some(secret) => (*secret).clone(),
            None => return Err("Proxy password must be a vault reference".into()),
        }
    };
    let proxy = ResolvedProxy {
        kind: config.kind.clone(),
        host: config.host.trim().into(),
        port: config.port,
        username: config.username.trim().into(),
        password,
    };
    reqwest::Proxy::all(proxy.to_url()).map_err(|_| "Proxy URL is invalid")?;
    Ok(Some(proxy))
}

// ── Tauri commands ─────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_app_proxy_config(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<editor::View, String> {
    let caller = editor::commands::owner(&app, &window)?;
    editor::state_db(&state, |db| {
        editor::application::Application::from_state(&state, db).project(caller)
    })
}
#[tauri::command]
pub async fn save_app_proxy_config(
    config: editor::Edit,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<editor::View, String> {
    if !crate::windowing::origin::main_shell_allowed(&app, &window) {
        return Err("proxy-editor-owner".into());
    }
    // Keep Vault lock and unlock outside the staged publication/rollback.
    let _transition = state.core.vault_transition.lock().await;
    let caller = editor::commands::owner(&app, &window)?;
    use tauri::Emitter;
    let _routes = crate::links::page::route_guard().map_err(String::from)?;
    let result = editor::state_db(&state, |db| {
        let application = editor::application::Application::from_state(&state, db);
        let proposal = application.propose(caller, &config)?;
        if AppProxyConfig::load_strict(&application.path)? != proposal.next {
            crate::links::page::suspend_application(&state)?;
        }
        application
            .commit(caller, &config, &proposal)
            .map(|saved| saved.view)
    });
    let _ = app.emit("browser-policy-changed", ());
    result
}

/// Legacy display-only endpoint. Authentication is never sent to JS;
/// the updater resolves its actual route entirely in Core.
#[tauri::command]
pub async fn get_app_proxy_url(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    if !crate::windowing::origin::main_shell_allowed(&app, &window) {
        return Err("Application proxy access denied".into());
    }
    let config = AppProxyConfig::load_strict(&default_app_proxy_path())?;
    let db = state.core.db.lock().map_err(|_| "Database unavailable")?;
    resolve_strict_with_db(&config, Some(&db), Some(&state.core.vault))?
        .map(|proxy| display_proxy_url(&proxy))
        .transpose()
}

fn display_proxy_url(proxy: &ResolvedProxy) -> Result<String, String> {
    let mut endpoint = url::Url::parse(&proxy.to_url()).map_err(|_| "Proxy URL is invalid")?;
    endpoint
        .set_password(None)
        .map_err(|_| "Proxy URL is invalid")?;
    endpoint
        .set_username("")
        .map_err(|_| "Proxy URL is invalid")?;
    endpoint.set_path("");
    endpoint.set_query(None);
    endpoint.set_fragment(None);
    Ok(endpoint.to_string())
}

#[cfg(test)]
mod route_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_endpoint_never_contains_authentication() {
        let proxy = ResolvedProxy {
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port: 3128,
            username: "test-user".into(),
            password: "test-password".into(),
        };
        let endpoint = display_proxy_url(&proxy).unwrap();
        let parsed = url::Url::parse(&endpoint).unwrap();
        assert!(parsed.username().is_empty());
        assert!(parsed.password().is_none());
        assert_eq!(parsed.host_str(), Some("127.0.0.1"));
        assert_eq!(parsed.port(), Some(3128));
    }

    #[test]
    fn strict_settings_fail_closed_on_invalid_configuration_and_locked_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.json");
        assert!(!AppProxyConfig::load_strict(&path).unwrap().enabled);
        std::fs::write(&path, "invalid").unwrap();
        assert!(AppProxyConfig::load_strict(&path).is_err());
        let mut config = AppProxyConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(resolve_strict_with_db(&config, None, None).is_err());
        config.host = "127.0.0.1".into();
        config.password_ref = "vault:missing".into();
        let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
        assert!(
            resolve_strict_with_db(&config, None, Some(&vault))
                .unwrap_err()
                .contains("unlock the vault")
        );
        config.password_ref.clear();
        assert_eq!(
            resolve_strict_with_db(&config, None, None)
                .unwrap()
                .unwrap()
                .host,
            "127.0.0.1"
        );
        config.mode = "session".into();
        config.session_id = "missing".into();
        assert!(resolve_strict_with_db(&config, None, Some(&vault)).is_err());
        config.enabled = false;
        assert_eq!(resolve_strict_with_db(&config, None, None).unwrap(), None);
    }

    #[test]
    fn config_round_trips_through_json() {
        let cfg = AppProxyConfig {
            enabled: true,
            mode: "manual".into(),
            session_id: String::new(),
            kind: "socks5".into(),
            host: "10.0.0.1".into(),
            port: 1080,
            username: "alice".into(),
            password_ref: "vault:abc".into(),
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppProxyConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.kind, "socks5");
        assert_eq!(back.port, 1080);
        assert_eq!(back.password_ref, "vault:abc");
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        // Forward-compat: an older/partial file must still deserialize.
        let cfg: AppProxyConfig = serde_json::from_str("{}").unwrap();
        assert!(!cfg.enabled);
        assert_eq!(cfg.mode, "manual");
        assert_eq!(cfg.kind, "http");
        assert_eq!(cfg.port, 3128);
    }

    #[test]
    fn to_url_http_with_auth_is_percent_encoded() {
        let p = ResolvedProxy {
            kind: "http".into(),
            host: "proxy.example.com".into(),
            port: 3128,
            username: "user name".into(),
            password: "p@ss/word".into(),
        };
        assert_eq!(
            p.to_url(),
            "http://user%20name:p%40ss%2Fword@proxy.example.com:3128"
        );
    }

    #[test]
    fn to_url_socks5_without_auth() {
        let p = ResolvedProxy {
            kind: "socks5".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            username: String::new(),
            password: String::new(),
        };
        assert_eq!(p.to_url(), "socks5://127.0.0.1:1080");
    }

    #[test]
    fn unknown_kind_falls_back_to_http_scheme() {
        let p = ResolvedProxy {
            kind: "weird".into(),
            host: "h".into(),
            port: 8080,
            username: String::new(),
            password: String::new(),
        };
        assert_eq!(p.to_url(), "http://h:8080");
    }
}
