//! The native routing decision is never derived from the renderer manifest.
//! No target has a G-CEF-01 receipt yet. Only a reviewed Core change may
//! admit a platform, independently of the module signing gate.
use super::reviews::{DENIED, STALE, Ticket};
use crate::state::AppState;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, EventTarget, Manager};

const SLUG: &str = "tao-browser";
const QUALIFIED: bool = false;

pub(super) fn available(state: &AppState) -> bool {
    QUALIFIED && state.plugins.link_activation(SLUG, Some(SLUG)).is_ok()
}

pub(super) fn deliver(
    app: &AppHandle,
    state: &AppState,
    ticket: &Ticket,
    live: impl Fn() -> bool,
) -> Result<(), &'static str> {
    if !QUALIFIED {
        return Err(DENIED);
    }
    let activated = state
        .plugins
        .link_activation(SLUG, Some(SLUG))
        .map_err(|_| DENIED)?;
    let main = app.get_webview_window("main").ok_or(STALE)?;
    if !crate::windowing::origin::main_shell_allowed(app, &main) || !live() {
        return Err(STALE);
    }
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| STALE)?
        .as_millis() as u64
        + 30_000;
    let receipt=state.plugins.invoke(SLUG,"links/open",json!({
        "url":ticket.href,"requestId":ticket.request_id,"source":ticket.source,
        "sourceModuleId":ticket.caller.module_id,"sourceWindow":ticket.caller.label,"expiresAtMs":expires,
    })).map_err(|_|DENIED)?;
    let current = state
        .plugins
        .link_activation(SLUG, Some(SLUG))
        .map_err(|_| STALE)?;
    if !std::sync::Arc::ptr_eq(&activated, &current)
        || !live()
        || receipt["status"] != "accepted"
        || receipt["requestId"] != ticket.request_id
    {
        return Err(STALE);
    }
    let id = receipt["operationId"].as_str().ok_or(STALE)?;
    uuid::Uuid::parse_str(id).map_err(|_| STALE)?;
    app.emit_to(EventTarget::labeled("main"), "core://browser-handoff", id)
        .map_err(|_| STALE)?;
    let _ = main.show();
    let _ = main.set_focus();
    Ok(())
}

pub(super) fn claim(state: &AppState, label: &str, id: &str) -> Result<Value, &'static str> {
    if label != "main" || uuid::Uuid::parse_str(id).is_err() || !available(state) {
        return Err(DENIED);
    }
    state
        .plugins
        .invoke(SLUG, "links/claim", json!({"operationId":id}))
        .map_err(|_| STALE)
}
