//! Handoffs require the current signed module activation. The URL is only
//! a proposal. Neither this lease nor a renderer record authorizes a page
//! connection without policy review and independent native admission.
use super::reviews::{DENIED, STALE, Ticket};
use crate::state::AppState;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, EventTarget, Manager};

const SLUG: &str = "tao-browser";

fn activated(state: &AppState) -> Result<std::sync::Arc<dyn Send + Sync>, &'static str> {
    let (activation, digest) = state.plugins.browser_package().map_err(|_| DENIED)?;
    if state.plugins.browser_policy_supported()
        || crate::plugin::verify::comparison_handoff(&digest)
    {
        Ok(activation)
    } else {
        Err(DENIED)
    }
}

pub(super) fn available(state: &AppState) -> bool {
    activated(state).is_ok()
}

pub(super) fn deliver(
    app: &AppHandle,
    state: &AppState,
    ticket: &Ticket,
    live: impl Fn() -> bool,
) -> Result<(), &'static str> {
    let _routes = super::page::route_guard()?;
    let initial = activated(state)?;
    let main = app.get_webview_window("main").ok_or(STALE)?;
    if !crate::windowing::origin::main_shell_allowed(app, &main) || !live() {
        return Err(STALE);
    }
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| STALE)?
        .as_millis() as u64
        + 30_000;
    let snapshot = super::page::snapshot(state, &Value::Null);
    let receipt=state.plugins.invoke(SLUG,"links/open",json!({
        "appSnapshot":snapshot,"stageReview":true,
        "url":ticket.href,"requestId":ticket.request_id,"source":ticket.source,
        "sourceModuleId":ticket.caller.module_id,"sourceWindow":ticket.caller.label,"expiresAtMs":expires,
    })).map_err(|_|DENIED)?;
    let current = activated(state).map_err(|_| STALE)?;
    if !std::sync::Arc::ptr_eq(&initial, &current)
        || !live()
        || receipt["requestId"] != ticket.request_id
    {
        return Err(STALE);
    }
    if receipt["status"] == "reviewRequired" {
        return Err("LINK_NETWORK_REVIEW");
    }
    if receipt["status"] != "accepted" && receipt["status"] != "stagedForReview" {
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
