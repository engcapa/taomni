//! Windows permits the foreground application to activate a different process's
//! window. Only accept the signed host's one-shot receipt for this live surface.
//! Neither a process ID nor an HWND is supplied by or returned to the WebView.
use super::{
    AppHandle, AppState, DENIED, SLUG, STALE, Value, WebviewWindow, WindowLease, json, live,
    route_guard,
};
use serde::Deserialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow,
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    pid: u32,
    window: u32,
}

pub(super) fn focus(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    lease: &WindowLease,
    surface: Uuid,
    document: u32,
    request: u32,
) -> Result<Value, &'static str> {
    let start = Instant::now();
    let _guard = route_guard()?;
    let epoch = live(app, window, state, lease)?;
    let source = HWND(window.hwnd().map_err(|_| STALE)?.0);
    if surface.is_nil() || document == 0 || request == 0
        || !state.plugins.browser_policy_supported()
        || !state.plugins.browser_host_running()
        || !(window.label() == "main" && lease.tab.is_none()
            || window.label().starts_with("plugin-plugin-")
                && lease.tab.as_deref().is_some_and(|t| t.slug == SLUG && t.kind == SLUG))
        // SAFETY: reading the current foreground HWND does not transfer ownership.
        || unsafe { GetForegroundWindow() } != source
    {
        return Err(DENIED);
    }
    let (original, digest) = state.plugins.browser_package().map_err(|_| DENIED)?;
    let payload = json!({
        "intent": "focusDevTools", "windowInstance": lease.page_window()?,
        "surfaceId": surface, "request": request, "document": document,
    });
    let reply = state
        .plugins
        .invoke(SLUG, "browser/openPage", payload)
        .map_err(|_| DENIED)?;
    let target: Target = serde_json::from_value(reply).map_err(|_| DENIED)?;
    let (active, hash) = state.plugins.browser_package().map_err(|_| STALE)?;
    if !Arc::ptr_eq(&original, &active)
        || hash != digest
        || !state.plugins.browser_host_running()
        || live(app, window, state, lease)? != epoch
        || target.pid == 0
        || target.pid == std::process::id()
        || target.window == 0
        || start.elapsed() > Duration::from_secs(2)
    {
        return Err(STALE);
    }

    let tool = HWND(target.window as usize as *mut _);
    let mut pid = 0;
    // SAFETY: both HWNDs are borrowed. Refuse a recycled, minimized or foreign
    // target, and never override an intervening switch to another application.
    unsafe {
        if GetAncestor(tool, GA_ROOT) != tool
            || !IsWindowVisible(tool).as_bool()
            || IsIconic(tool).as_bool()
            || GetWindowThreadProcessId(tool, Some(&mut pid)) == 0
            || pid != target.pid
            || GetForegroundWindow() != source
            || !SetForegroundWindow(tool).as_bool()
        {
            return Err(STALE);
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::page::launch::Intent;

    #[test]
    fn tool_focus_never_takes_a_window_or_process_from_the_renderer() {
        let intent = json!({"intent":"focusDevTools", "surfaceId":Uuid::new_v4(), "request":1, "document":3});
        assert!(serde_json::from_value::<Intent>(intent.clone()).is_ok());
        for field in ["window", "pid", "windowInstance", "generation", "address"] {
            let mut forged = intent.clone();
            forged[field] = json!(12);
            assert!(serde_json::from_value::<Intent>(forged).is_err());
        }
    }
}
