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
use std::sync::Arc;
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;

const SLUG: &str = "tao-browser";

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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    tab_id: String,
    identity_id: String,
    ephemeral: bool,
    host_instance: String,
    revision: u64,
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
    let surface_id = Uuid::new_v4().to_string();
    let owner = json!({
        "windowInstance":lease.page_window()?.to_string(),
        "surfaceId":surface_id, "hostInstance":request.host_instance,
        "identityId":request.identity_id, "routeRevision":request.revision,
        "generation":state.core._profile.generation.as_str(),
    });
    let mut params = json!({
        "owner":owner, "address":request.address, "tabId":request.tab_id,
        "ephemeral":request.ephemeral,
    });
    route_snapshot(&mut params, true);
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
