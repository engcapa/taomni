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
mod application;
#[cfg(windows)]
mod devtools;
mod download;
mod drafts;
mod independent;
pub(crate) use independent::collect as collect_browser_proxies;
mod launch;
#[cfg(target_os = "linux")]
mod preedit;
mod prompt;
mod proxy_editor;
mod relay;
pub(crate) use application::{before_credential_write, before_session_write};
pub(super) use launch::Launches;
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
    suspend_routes(state, true, Some(Vec::new()))
}

fn suspend_routes(
    state: &AppState,
    application: bool,
    bindings: Option<Vec<Uuid>>,
) -> Result<(), String> {
    if state.plugins.browser_host_running() && state.plugins.browser_policy_supported() {
        state
            .plugins
            .invoke(
                SLUG,
                "browser/openPage",
                json!({"intent":"suspendRoutes", "application":application, "bindings":bindings}),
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

pub(super) fn snapshot(state: &AppState, payload: &Value) -> Value {
    let mut value = application::Snapshot::read(state, payload).value.clone();
    if let Ok(entries) = independent::projections(state)
        && entries.as_object().is_some_and(|items| !items.is_empty())
    {
        value["independent"] = entries;
    }
    value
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
    if command == "browser/edit" && payload["edit"]["action"] == "bindProxy" {
        return Err(denied());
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
    request_id: Option<Uuid>,
    #[serde(default)]
    language: prompt::Language,
    #[serde(skip)]
    immediate: bool,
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
            || self.request_id.is_some_and(|id| id.get_version_num() != 4)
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
            || if self.immediate {
                self.address != "about:blank" || self.ephemeral || self.review_id.is_some()
            } else {
                validate_web_url(&self.address)
                    .map_err(|_| DENIED)?
                    .as_str()
                    != self.address
            }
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
    pending: launch::Pending,
) -> Result<Value, &'static str> {
    let routes = route_guard()?;
    let epoch = live(app, window, state, &lease)?;
    let source_allowed = match lease.tab.as_deref() {
        None => window.label() == "main",
        Some(tab) => {
            window.label().starts_with("plugin-plugin-") && tab.slug == SLUG && tab.kind == SLUG
        }
    };
    if !source_allowed
        || !(request.immediate
            || taomni_browser_routing::browser_web::accepts(
                &validate_web_url(&request.address).map_err(|_| DENIED)?,
            )
            || crate::plugin::verify::workbench_site(&request.address))
    {
        return Err(DENIED);
    }
    // An arbitrary caller without an installed, enabled browser has no
    // authorization to start a page. Only a previously bound activation
    // can go stale while the native review or the launch is in flight.
    let (original, digest) = state.plugins.browser_package().map_err(|_| DENIED)?;
    let current = || {
        let (active, hash) = state.plugins.browser_package().map_err(|_| STALE)?;
        if live(app, window, state, &lease)? != epoch
            || !Arc::ptr_eq(&original, &active)
            || hash != digest
            || !pending.current()
        {
            return Err(STALE);
        }
        Ok(())
    };
    let v3 = state.plugins.browser_policy_supported();
    if v3 != request.route_revision.is_some()
        || v3 != request.request_id.is_some()
        || !v3 && (request.review_id.is_some() || request.immediate)
    {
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
    let invoke = |params| {
        state
            .plugins
            .invoke(SLUG, "browser/openPage", params)
            .map_err(|_| DENIED)
    };
    let diagnostic;
    let reply = if v3 {
        params["settingsRevision"] = request.revision.into();
        params["reviewId"] = json!(request.review_id);
        params["appSnapshot"] = snapshot(state, &params);
        let review = launch::review(&mut params, digest.clone(), request.immediate);
        let proposal = launch::validate(invoke(params.clone())?, review, request.route_revision)?;
        drop(routes);
        current()?;
        let Some(mode) = prompt::choose(window, &proposal, request.language, &pending)? else {
            return Ok(json!({"status":"cancelled"}));
        };
        diagnostic = mode == taomni_browser_routing::launch::Mode::Diagnostic;
        let _routes = route_guard()?;
        current()?;
        launch::approve(state, &mut params, proposal, mode)?;
        current()?;
        invoke(params)?
    } else {
        diagnostic = false;
        route_snapshot(&mut params, true);
        invoke(params)?
    };
    current()?;
    if diagnostic {
        if reply != json!({"status":"diagnostic"}) {
            return Err(DENIED);
        }
        let _ = app.emit("browser-policy-changed", ());
        return Ok(reply);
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
    let lease = WindowLease::acquire(&mut window.resources_table());
    let request = if request.get("intent").is_some() {
        match serde_json::from_value(request).map_err(|_| DENIED)? {
            #[cfg(target_os = "linux")]
            launch::Intent::SyncPreedit { window_instance } => {
                return preedit::sync(window, lease, window_instance);
            }
            #[cfg(windows)]
            launch::Intent::FocusDevTools {
                surface_id,
                document,
                request,
            } => {
                return tauri::async_runtime::spawn_blocking(move || {
                    let state = app.state::<AppState>();
                    devtools::focus(&app, &window, &state, &lease, surface_id, document, request)
                })
                .await
                .map_err(|_| DENIED)?;
            }
            launch::Intent::IndependentProxy(request) => {
                return proxy_editor::handle(app, window, lease, request).await;
            }
            launch::Intent::DraftChannel { handoff } => {
                return tauri::async_runtime::spawn_blocking(move || {
                    drafts::pair(&app, &window, &lease, handoff).map(Value::String)
                })
                .await
                .map_err(|_| DENIED)?;
            }
            launch::Intent::Download(request) => {
                return download::handle(app, window, lease, request).await;
            }
            launch::Intent::Cancel { request_id } => {
                lease.ledger.1.cancel(request_id);
                return Ok(Value::Null);
            }
            launch::Intent::Diagnostic {
                request_id,
                language,
                identity_id,
                host_instance,
                revision,
                route_revision,
            } => Request {
                immediate: true,
                request_id: Some(request_id),
                language,
                identity_id,
                host_instance,
                revision,
                route_revision: Some(route_revision),
                review_id: None,
                address: "about:blank".into(),
                ephemeral: false,
                tab_id: format!("diagnostic/{request_id}"),
            },
        }
    } else {
        serde_json::from_value(request).map_err(|_| DENIED)?
    };
    request.check()?;
    let pending = lease
        .ledger
        .1
        .begin(request.request_id.unwrap_or_else(Uuid::new_v4))?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        open(&app, &window, &state, lease, request, pending)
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
