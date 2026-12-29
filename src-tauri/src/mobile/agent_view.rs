use super::Core;
use crate::state::{AppState, CcPermissionDecision};
use serde_json::{Value, json};

fn available_on_mobile(confirmation: &Value) -> bool {
    !confirmation["tool"]
        .as_str()
        .is_some_and(crate::agent::browser_off::reserved)
}

#[cfg(test)]
#[test]
fn browser_off_never_inherits_a_mobile_decision_or_changes_other_tools() {
    for tool in [
        "browser.navigate",
        "mcp__taomni_control__browser_read",
        "desktop_browser",
    ] {
        for supported in [true, false] {
            assert!(!available_on_mobile(&json!({
                "id":"legacy", "thread_id":"old", "tool":tool,
                "supported":supported, "decision":"approve",
            })));
        }
    }
    for tool in [
        "session_open",
        "tab_open_file_browser",
        "ACP permission",
        "run_in_terminal",
    ] {
        assert!(available_on_mobile(&json!({"tool":tool})));
    }
}

pub fn confirmations(state: &AppState, thread: &str) -> Vec<Value> {
    let pending = state
        .core
        .agent
        .cc_pending_permissions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    state
        .legacy
        .mobile
        .confirmations
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .filter(|v| {
            v["thread_id"] == thread
                && available_on_mobile(v)
                && (v["supported"] == false
                    || v["id"].as_str().is_some_and(|id| pending.contains_key(id)))
        })
        .map(|v| json!({"id":v["id"],"tool":v["tool"],"supported":v["supported"]}))
        .collect()
}
pub fn confirm(
    state: &AppState,
    id: &str,
    cid: &str,
    decision: &str,
    app: Option<&tauri::AppHandle>,
) -> Result<(), String> {
    let tid = id.strip_prefix("thread:").ok_or("session_not_found")?;
    let value = match decision {
        "approve" => CcPermissionDecision::Allow,
        "reject" => CcPermissionDecision::Deny,
        _ => return Err("invalid_decision".into()),
    };
    let known = state
        .legacy
        .mobile
        .confirmations
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(cid)
        .cloned();
    let Some(known) = known.filter(|v| v["thread_id"] == tid) else {
        return Err("not_supported_on_mobile".into());
    };
    if !available_on_mobile(&known) || known["supported"] != true {
        return Err("not_supported_on_mobile".into());
    }
    let sender = state
        .core
        .agent
        .cc_pending_permissions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(cid)
        .ok_or("already_resolved")?;
    sender.send(value).map_err(|_| "already_resolved")?;
    // A desktop window may still show this card; deciding on the phone must
    // clear it instead of leaving a dead prompt (issue #869).
    if let Some(app) = app {
        crate::windowing::thread_delivery::broadcast_cc_permission_resolved(
            app,
            Some(cid),
            Some(tid),
        );
    }
    state.legacy.mobile.events.publish(json!({"type":"task_status", "task_id":id,"status":"running","summary":"confirmation_resolved"}));
    Ok(())
}
pub async fn stop(core: &Core, id: &str) -> Result<(), String> {
    stop_as(core, id, None).await
}
pub async fn stop_as(core: &Core, id: &str, device: Option<&str>) -> Result<(), String> {
    let state = core.state();
    if let Some(tid) = id.strip_prefix("thread:") {
        crate::chat::stop_thread_runtime_inner(tid, core.app().as_ref(), &state).await;
    } else if let Some(tid) = id.strip_prefix("term:") {
        let gate = state.legacy.mobile.broker.gate(tid)?;
        let _guard = gate.lock().await;
        let running = state
            .legacy
            .mobile
            .broker
            .terminals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(tid)
            .is_some_and(|t| t.running);
        if !running {
            return Ok(());
        }
        state
            .legacy
            .mobile
            .broker
            .ensure_device_holder(tid, device.ok_or("not_holder")?)?;
        crate::terminal::write_terminal_inner(&state, tid, "Aw==").await?; // PTY Ctrl-C to the foreground group
    } else {
        return Err("session_not_found".into());
    }
    Ok(())
}
pub async fn message(core: Core, id: &str, text: &str) -> Result<(), String> {
    let tid = id.strip_prefix("thread:").ok_or("agent_only")?.to_owned();
    if text.len() > 32768 {
        return Err("message_too_large".into());
    }
    if text.trim().is_empty() {
        return Err("invalid_message".into());
    }
    let state = core.state();
    // Shared with desktop preparation: reserve before spawn, including the
    // pre-provider phase where ChatRunRegistry otherwise has no entry yet.
    let running = state.core.agent.chat_runs.lock().await.contains_key(&tid);
    if running {
        return Err("turn_in_progress".into());
    }
    let thread = {
        let db = state.core.db.lock().map_err(|_| "database_unavailable")?;
        crate::chat::store::get_thread(&db, &tid)
            .map_err(|_| "database_unavailable")?
            .ok_or("session_not_found")?
    };
    if core.app().is_none()
        && (matches!(thread.provider_id.as_str(), "claude-code" | "codex")
            || crate::agent::acp_bridge::profile_id_from_provider_id(&thread.provider_id).is_some())
    {
        return Err("desktop_required".into());
    }
    let req: crate::chat::ChatSendRequest =
        serde_json::from_value(json!({"thread_id":tid,"content":text,"terminal_context":null}))
            .map_err(|_| "invalid_message")?;
    let guard = super::turn::TurnGuard::reserve(&state.legacy.mobile, &tid)?;
    drop(state);
    tokio::spawn(async move {
        let state = core.state();
        let _result = crate::chat::chat_stream_inner(req, core.app(), &state, Some(guard)).await;
    });
    Ok(())
}
