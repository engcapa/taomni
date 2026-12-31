//! Page admission belongs to Core. A normal URL handoff or generic plugin
//! invocation never returns a page capability. The current platform gate
//! remains closed until an actual signed runtime passes G-CEF-01.
use super::{
    browser,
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
        || !(browser::available(state) || crate::plugin::verify::workbench_site(&request.address))
    {
        return Err(DENIED);
    }
    let activation = || {
        state
            .plugins
            .link_activation(SLUG, Some(SLUG))
            .map_err(|_| STALE)
    };
    let original = activation()?;
    let surface_id = Uuid::new_v4().to_string();
    let owner = json!({
        "windowInstance":lease.page_window()?.to_string(),
        "surfaceId":surface_id, "hostInstance":request.host_instance,
        "identityId":request.identity_id, "routeRevision":request.revision,
        "generation":state.core._profile.generation.as_str(),
    });
    let reply = state
        .plugins
        .invoke(
            SLUG,
            "browser/openPage",
            json!({
                "owner":owner, "address":request.address, "tabId":request.tab_id,
                "ephemeral":request.ephemeral,
            }),
        )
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
    fn webview_cannot_pick_its_own_transport_or_owner() {
        let request = json!({"tabId":"workbench/1","hostInstance":Uuid::new_v4().to_string(),
            "ephemeral":true,"identityId":"private","address":"https://example.org/","revision":0});
        serde_json::from_value::<Request>(request.clone())
            .unwrap()
            .check()
            .unwrap();
        for field in [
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
