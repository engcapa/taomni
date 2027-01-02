//! Resolve the committed Settings selection inside Core. The activated
//! host receives an endpoint, a revision and the requirement for a relay.
//! A failed resolution is itself a new, blocked snapshot.
use super::{independent, route_guard, suspend_routes};
use crate::{
    proxy::{self, AppProxyConfig, ResolvedProxy},
    state::AppState,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use taomni_browser_routing::proxy_endpoint::Endpoint;
use zeroize::Zeroize;

pub(super) struct Snapshot {
    pub value: Value,
    pub credentials: Option<ResolvedProxy>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if let Some(proxy) = &mut self.credentials {
            proxy.password.zeroize();
            proxy.username.zeroize();
        }
    }
}

fn settings(state: &AppState) -> Result<AppProxyConfig, String> {
    AppProxyConfig::load_strict(&state.core.paths.config.join("taomni/proxy.json"))
}

pub(super) fn expand(state: &AppState, config: &AppProxyConfig) -> Result<AppProxyConfig, String> {
    if !config.enabled || config.mode != "session" {
        return Ok(config.clone());
    }
    let db = state
        .core
        .db
        .lock()
        .map_err(|_| "proxy-session-unavailable")?;
    proxy::session_proxy_config(&db, config.session_id.trim())
}

pub(super) fn revision(
    config: &AppProxyConfig,
    active: &AppProxyConfig,
    credential: &[u8],
) -> String {
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&(config, active)).expect("proxy configuration serializes"));
    digest.update(credential);
    hex::encode(digest.finalize())
}

impl Snapshot {
    pub fn read(state: &AppState, payload: &Value) -> Self {
        let route = settings(state).and_then(|config| {
            let active = expand(state, &config)?;
            let stamp = || {
                if !active.enabled || active.password_ref.is_empty() {
                    Ok(Vec::new())
                } else {
                    state.core.vault.proxy_revision(&active.password_ref)
                }
            };
            let before = stamp()?;
            let proxy = proxy::resolve_strict_with_db(&active, None, Some(&state.core.vault))?;
            let fixture = payload
                .get("address")
                .or_else(|| payload.get("input"))
                .and_then(Value::as_str)
                .filter(|v| crate::plugin::verify::workbench_site(v))
                .and_then(|_| crate::plugin::verify::workbench_proxy());
            if before != stamp()? {
                return Err("browser-route-stale".into());
            }
            Self::resolved(revision(&config, &active, &before), proxy, fixture)
        });
        route.unwrap_or_else(|_| Self {
            value: json!({"network":{"mode":"reconfigure"},"revision":"0"}),
            credentials: None,
        })
    }

    pub(super) fn resolved(
        revision: String,
        proxy: Option<ResolvedProxy>,
        fixture: Option<u16>,
    ) -> Result<Self, String> {
        let mut result = Self {
            value: json!({"network":{"mode":"direct"},"revision":revision}),
            credentials: proxy,
        };
        if let Some(config) = &result.credentials {
            let endpoint = Endpoint::parse(&config.kind, &config.host, config.port)?;
            let authenticated = endpoint.authenticated(&config.username, &config.password)?;
            if fixture.is_some_and(|port| {
                endpoint.host != "127.0.0.1" || endpoint.port != port || config.kind != "http"
            }) {
                return Err("browser-fixture-route".into());
            }
            result.value["network"] = json!({"mode":"manual","kind":config.kind,
                "host":endpoint.host,"port":endpoint.port});
            result.value["authenticated"] = authenticated.into();
            if !authenticated {
                result.credentials = None;
            }
        }
        Ok(result)
    }
}

pub(crate) struct Publication<'a> {
    _routes: std::sync::MutexGuard<'static, ()>,
    changed: bool,
    app: &'a tauri::AppHandle,
}

impl Drop for Publication<'_> {
    fn drop(&mut self) {
        if self.changed {
            use tauri::Emitter;
            let _ = self.app.emit("browser-policy-changed", ());
        }
    }
}

fn protect<'a>(
    state: &AppState,
    app: &'a tauri::AppHandle,
    selected: impl Fn(&AppProxyConfig) -> bool,
) -> Result<Publication<'a>, String> {
    let guard = route_guard()?;
    let mut changed = false;
    if state.plugins.browser_host_running() && state.plugins.browser_policy_supported() {
        let application = settings(state)
            .map(|c| c.enabled && selected(&c))
            .unwrap_or(true);
        let bindings = independent::affected(state, selected).ok();
        changed = application || bindings.as_ref().is_none_or(|keys| !keys.is_empty());
        if changed {
            suspend_routes(state, application, bindings)?;
        }
    }
    Ok(Publication {
        _routes: guard,
        changed,
        app,
    })
}

// Always acquire the publication guard before locking the session DB.
pub(crate) fn before_session_write<'a>(
    state: &AppState,
    app: &'a tauri::AppHandle,
    id: &str,
) -> Result<Publication<'a>, String> {
    protect(state, app, |config| {
        config.mode == "session" && config.session_id.trim() == id
    })
}

pub(crate) fn before_credential_write<'a>(
    state: &AppState,
    app: &'a tauri::AppHandle,
    id: &str,
) -> Result<Publication<'a>, String> {
    protect(state, app, |c| {
        expand(state, c)
            .map(|current| current.password_ref == format!("vault:{id}"))
            .unwrap_or(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshots_are_rotation_sensitive_without_exposing_a_vault_reference_or_password() {
        let config = AppProxyConfig {
            mode: "session".into(),
            session_id: "private-session-id".into(),
            enabled: true,
            ..Default::default()
        };
        let ordinary = AppProxyConfig {
            enabled: true,
            host: "proxy.test".into(),
            port: 3128,
            kind: "http".into(),
            username: "private-username".into(),
            password_ref: "vault:private-row".into(),
            ..Default::default()
        };
        let a = revision(&config, &ordinary, &[1; 32]);
        assert_ne!(a, revision(&config, &ordinary, &[2; 32]));
        let proxy = ResolvedProxy {
            kind: "http".into(),
            host: "proxy.test".into(),
            port: 3128,
            username: ordinary.username.clone(),
            password: "private-password".into(),
        };
        assert!(Snapshot::resolved(a.clone(), Some(proxy.clone()), Some(3128)).is_err());
        let snap = Snapshot::resolved(a, Some(proxy), None).unwrap();
        assert_eq!(snap.value["authenticated"], true);
        assert_eq!(snap.value["network"]["mode"], "manual");
        assert!(!snap.value.to_string().contains("private-"));
        assert!(snap.credentials.is_some());
    }
}
