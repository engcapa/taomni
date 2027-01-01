//! Page admission belongs to Core. A normal URL handoff or generic plugin
//! invocation never returns a page capability. Require the verified active
//! browser installation and its network permission for a workbench page.
use super::{
    ipc::live,
    reviews::{DENIED, STALE, WindowLease},
    validate_web_url,
};
use crate::{state::AppState, windowing::origin::local_origin_allowed};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use uuid::Uuid;

const SLUG: &str = "tao-browser";

/// The profile has one application proxy. Hold this barrier across publication
/// or snapshot + admission, never while waiting for a user decision.
static ROUTES: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn route_guard() -> Result<std::sync::MutexGuard<'static, ()>, &'static str> {
    ROUTES.lock().map_err(|_| STALE)
}

pub(crate) fn suspend_application(state: &AppState) -> Result<(), String> {
    if state.plugins.browser_host_running() && state.plugins.browser_policy_supported() {
        state
            .plugins
            .invoke(
                SLUG,
                "browser/state",
                json!({"appSnapshot":{
                    "revision":Uuid::new_v4().simple().to_string(), "network":{"mode":"reconfigure"}
                }}),
            )
            .map_err(|_| "browser-route-busy".to_string())?;
    }
    Ok(())
}

// Forward only a non-secret endpoint to the activated browser host. Never
// include a password, session identifier or vault reference in page IPC.
fn application_route(config: &crate::proxy::AppProxyConfig, fixture: Option<u16>) -> Value {
    let denied = || json!({"mode":"reconfigure"});
    if config.enabled
        && (config.mode != "manual"
            || !config.username.is_empty()
            || !config.password_ref.is_empty())
    {
        return denied();
    }
    match crate::proxy::resolve_strict_with_db(config, None, None) {
        Ok(None) if !config.enabled => json!({"mode":"direct"}),
        Ok(Some(proxy))
            if fixture.is_none_or(|port| {
                proxy.host == "127.0.0.1" && proxy.port == port && proxy.kind == "http"
            }) =>
        {
            json!({"mode":"manual", "kind":proxy.kind, "host":proxy.host, "port":proxy.port})
        }
        _ => denied(),
    }
}

// A preview carries no authority. Re-read the committed Settings route on
// the blocking worker at page admission, even if a preview was just produced.
pub(crate) fn route_snapshot(payload: &mut Value, activated: bool) {
    let Some(args) = payload.as_object_mut() else {
        return;
    };
    args.remove("applicationRoute");
    if activated {
        let fixture = args
            .get("address")
            .or_else(|| args.get("input"))
            .and_then(Value::as_str)
            .filter(|address| crate::plugin::verify::workbench_site(address))
            .and_then(|_| crate::plugin::verify::workbench_proxy());
        let route =
            crate::proxy::AppProxyConfig::load_strict(&crate::proxy::default_app_proxy_path())
                .map(|config| application_route(&config, fixture))
                .unwrap_or_else(|_| json!({"mode":"reconfigure"}));
        args.insert("applicationRoute".into(), route);
    }
}

fn snapshot(state: &AppState, payload: &Value) -> Value {
    let path = state.core.paths.config.join("taomni/proxy.json");
    let config = crate::proxy::AppProxyConfig::load_strict(&path);
    let fixture = payload
        .get("address")
        .or_else(|| payload.get("input"))
        .and_then(Value::as_str)
        .filter(|address| crate::plugin::verify::workbench_site(address))
        .and_then(|_| crate::plugin::verify::workbench_proxy());
    let network = config
        .as_ref()
        .map(|c| application_route(c, fixture))
        .unwrap_or_else(|_| json!({"mode":"reconfigure"}));
    let bytes = config
        .as_ref()
        .ok()
        .and_then(|c| serde_json::to_vec(c).ok())
        .unwrap_or_default();
    json!({"network":network, "revision":hex::encode(Sha256::digest(bytes))})
}

/// Only the local desktop can supply the native owner. Never forward a
/// renderer's application route, credential reference or launch authority.
pub(crate) fn control_payload(
    window: &WebviewWindow,
    state: &AppState,
    command: &str,
    payload: &mut Value,
) -> Result<(), taomni_plugin_api::RpcError> {
    let denied =
        || taomni_plugin_api::RpcError::from_code(taomni_plugin_api::ErrorCode::PermissionDenied);
    let app = window.app_handle();
    if !local_origin_allowed(app, window) {
        return Err(denied());
    }
    let activated = state.plugins.browser_page_activation().is_ok();
    if payload.is_null() && command == "browser/state" {
        *payload = json!({});
    }
    let args = payload.as_object_mut().ok_or_else(denied)?;
    if [
        "appSnapshot",
        "windowInstance",
        "applicationRoute",
        "launch",
        "noSandbox",
    ]
    .iter()
    .any(|field| args.contains_key(*field))
    {
        return Err(denied());
    }
    if !state.plugins.browser_policy_supported() {
        if command == "browser/resolve" {
            route_snapshot(payload, activated);
        }
    } else if activated {
        let lease = WindowLease::acquire(&mut window.resources_table());
        live(app, window, state, &lease).map_err(|_| denied())?;
        if !(window.label() == "main" && lease.tab.is_none()
            || window.label().starts_with("plugin-plugin-")
                && lease
                    .tab
                    .as_ref()
                    .is_some_and(|t| t.slug == SLUG && t.kind == SLUG))
        {
            return Err(denied());
        }
        if command == "browser/resolve" {
            payload["windowInstance"] = lease
                .page_window()
                .map_err(|_| denied())?
                .to_string()
                .into();
        }
        payload["appSnapshot"] = snapshot(state, payload);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    tab_id: String,
    identity_id: String,
    ephemeral: bool,
    host_instance: String,
    revision: u64,
    route_revision: Option<u64>,
    review_id: Option<String>,
    address: String,
}

fn canonical_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| !id.is_nil() && id.to_string() == value)
}

impl Request {
    fn check(&self) -> Result<(), &'static str> {
        if !canonical_uuid(&self.host_instance)
            || !(if self.ephemeral {
                self.identity_id == "private"
            } else {
                canonical_uuid(&self.identity_id)
            })
            || self.tab_id.is_empty()
            || self.tab_id.len() > 160
            || self.tab_id.chars().any(char::is_control)
            || self
                .review_id
                .as_ref()
                .is_some_and(|id| !canonical_uuid(id))
            || self.route_revision.is_some_and(|v| v > i32::MAX as u64)
            || self.revision > i32::MAX as u64
            || self.address.len() > 8192
            || validate_web_url(&self.address)
                .map_err(|_| DENIED)?
                .as_str()
                != self.address
        {
            return Err(DENIED);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Endpoint {
    surface_id: String,
    port: u16,
    server_proof: String,
    token: String,
}

fn open(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    lease: WindowLease,
    request: Request,
) -> Result<Value, &'static str> {
    let _routes = route_guard()?;
    let epoch = live(app, window, state, &lease)?;
    let source_allowed = match lease.tab.as_deref() {
        None => window.label() == "main",
        Some(tab) => {
            window.label().starts_with("plugin-plugin-") && tab.slug == SLUG && tab.kind == SLUG
        }
    };
    if !source_allowed
        || !(taomni_browser_routing::public_web::accepts(
            &validate_web_url(&request.address).map_err(|_| DENIED)?,
        ) || crate::plugin::verify::workbench_site(&request.address))
    {
        return Err(DENIED);
    }
    let activation = || state.plugins.browser_page_activation().map_err(|_| STALE);
    let original = activation()?;
    let v3 = state.plugins.browser_policy_supported();
    if v3 != request.route_revision.is_some() || !v3 && request.review_id.is_some() {
        return Err(STALE);
    }
    let surface_id = Uuid::new_v4().to_string();
    let owner = json!({
        "windowInstance":lease.page_window()?.to_string(),
        "surfaceId":surface_id, "hostInstance":request.host_instance,
        "identityId":request.identity_id, "routeRevision":request.route_revision.unwrap_or(request.revision),
        "generation":state.core._profile.generation.as_str(),
    });
    let mut params = json!({
        "owner":owner, "address":request.address, "tabId":request.tab_id,
        "ephemeral":request.ephemeral,
    });
    if v3 {
        params["settingsRevision"] = request.revision.into();
        params["reviewId"] = json!(request.review_id);
        params["appSnapshot"] = snapshot(state, &params);
    } else {
        route_snapshot(&mut params, true);
    }
    let reply = state
        .plugins
        .invoke(SLUG, "browser/openPage", params)
        .map_err(|_| DENIED)?;
    // If the activation or window changed, the unclaimed one-shot port
    // must expire without starting any navigation.
    if live(app, window, state, &lease)? != epoch || !Arc::ptr_eq(&original, &activation()?) {
        return Err(STALE);
    }
    let endpoint: Endpoint = serde_json::from_value(reply).map_err(|_| DENIED)?;
    if endpoint.surface_id != surface_id
        || endpoint.port < 1024
        || endpoint.token == endpoint.server_proof
        || !canonical_uuid(&endpoint.token)
        || !canonical_uuid(&endpoint.server_proof)
    {
        return Err(DENIED);
    }
    if v3 {
        let _ = app.emit("browser-policy-changed", ());
    }
    Ok(
        json!({"owner":owner, "port":endpoint.port, "token":endpoint.token,
              "serverProof":endpoint.server_proof}),
    )
}

#[tauri::command]
pub(crate) async fn core_browser_page(
    app: AppHandle,
    window: WebviewWindow,
    request: Value,
) -> Result<Value, &'static str> {
    if !local_origin_allowed(&app, &window) {
        return Err(DENIED);
    }
    let request: Request = serde_json::from_value(request).map_err(|_| DENIED)?;
    request.check()?;
    let lease = WindowLease::acquire(&mut window.resources_table());
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        open(&app, &window, &state, lease, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_snapshot_contains_no_credentials_or_unpinned_routes() {
        let mut config = crate::proxy::AppProxyConfig::default();
        assert_eq!(
            application_route(&config, Some(39001)),
            json!({"mode":"direct"})
        );
        config.enabled = true;
        config.host = "127.0.0.1".into();
        config.port = 39001;
        let denied = json!({"mode":"reconfigure"});
        assert_eq!(application_route(&config, Some(39002)), denied);
        assert_eq!(
            application_route(&config, Some(39001)),
            json!({"mode":"manual", "kind":"http",
            "host":"127.0.0.1", "port":39001})
        );
        config.host = "proxy.example.org".into();
        assert_eq!(
            application_route(&config, None)["host"],
            "proxy.example.org"
        );
        config.password_ref = "vault:fixture".into();
        assert_eq!(application_route(&config, None), denied);
        assert_eq!(application_route(&config, Some(39001)), denied);
        config.password_ref.clear();
        config.mode = "session".into();
        assert_eq!(application_route(&config, Some(39001)), denied);
        let mut attempt = json!({"input":"a","applicationRoute":{"mode":"direct"}});
        route_snapshot(&mut attempt, false);
        assert_eq!(attempt, json!({"input":"a"}));
    }

    #[test]
    fn webview_cannot_pick_its_own_transport_or_owner() {
        let request = json!({"tabId":"workbench/1","hostInstance":Uuid::new_v4().to_string(),
            "ephemeral":true,"identityId":"private","address":"https://example.org/","revision":0});
        serde_json::from_value::<Request>(request.clone())
            .unwrap()
            .check()
            .unwrap();
        for field in [
            "applicationRoute",
            "owner",
            "port",
            "token",
            "surfaceId",
            "generation",
            "windowInstance",
            "path",
        ] {
            let mut changed = request.clone();
            changed[field] = json!("injected");
            assert!(serde_json::from_value::<Request>(changed).is_err());
        }
        for (field, value) in [
            ("identityId", "default"),
            ("tabId", ""),
            ("address", "file:///tmp"),
            ("address", "https://secret@example.org/"),
            ("address", "https://example.org/\n"),
        ] {
            let mut changed = request.clone();
            changed[field] = json!(value);
            assert!(
                serde_json::from_value::<Request>(changed)
                    .unwrap()
                    .check()
                    .is_err()
            );
        }
    }
}
