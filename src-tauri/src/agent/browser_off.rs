//! TASK-06A. Core has no Agent browser service. Reject a browser tool before
//! looking up a session, opening a route, or publishing any approval. This is
//! a negative boundary only. Neither plugin presence nor legacy grants enable it.
use rmcp::handler::server::tool::ToolRouter;

pub(crate) const UNAVAILABLE: &str =
    "agent-browser-unavailable: Taomni Agent browser control is unavailable.";

/// The existing Taomni tool names and Claude/Grok wrappers are identifiers,
/// never prefixes of user prose or arbitrary arguments. Do not interfere with
/// an unrelated MCP server, file browsers, Web search or saved session opening.
pub(crate) fn reserved(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let name = lower.strip_prefix("mcp__").unwrap_or(&lower);
    let tool = match name.split_once("__") {
        Some(("taomni" | "taomni_control" | "taomni_sql" | "taomni_redis", tool)) => tool.trim(),
        Some(("browser" | "tao-browser" | "tao_browser" | "taomni_browser", _)) => return true,
        Some(_) => return false,
        None => name,
    };
    [
        "browser",
        "tao-browser",
        "tao_browser",
        "taomni_browser",
        "desktop_browser",
        "remote_browser",
        "agent_browser",
        "agent.browser",
    ]
    .iter()
    .any(|stem| {
        tool.strip_prefix(stem)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with(['_', '.', '-', '/', ':']))
    })
}

pub(crate) fn check(name: &str) -> Result<(), &'static str> {
    if reserved(name) {
        Err(UNAVAILABLE)
    } else {
        Ok(())
    }
}

pub(crate) fn check_round(calls: &[crate::llm::ChatToolCall]) -> Result<(), &'static str> {
    calls.iter().try_for_each(|call| check(&call.name))
}

/// ACP can return only a cancelled outcome. Report the reason privately to
/// the current thread owner. An unavailable action never needs a responder,
/// so there is no broadcast, pending entry, permission or mobile notification.
pub(crate) fn notify(app: &tauri::AppHandle, thread_id: &str) {
    use tauri::Manager;
    let state = app.state::<crate::state::AppState>();
    notify_owner(app, &state.core.agent.thread_windows, thread_id);
}

pub(crate) fn notify_owner(
    bus: &impl crate::windowing::thread_delivery::EventBus,
    windows: &crate::windowing::thread_delivery::ThreadWindows,
    thread_id: &str,
) {
    use crate::windowing::thread_delivery::{Delivery, plan_delivery};
    if let Delivery::Target(label) = plan_delivery(bus, windows, thread_id) {
        bus.emit_to_label(
            &label,
            "agent-browser-unavailable",
            serde_json::json!({"windowLabel": label}),
        );
    }
}

/// Apply the same deny rule to invocation and discovery on the existing
/// loopback servers. There is no new browser route or listening socket.
pub(super) fn scoped_routes<S: Send + Sync + 'static>(mut router: ToolRouter<S>) -> ToolRouter<S> {
    for entry in router.list_all() {
        if reserved(&entry.name) {
            router.remove_route(&entry.name);
        }
    }
    router
}

#[cfg(test)]
mod tests;
