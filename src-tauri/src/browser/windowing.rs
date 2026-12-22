//! Detached browser window creation and lifecycle hooks (contract §10.4).
//!
//! Detached windows are owned by Core's browser service: `browser-<uuid>`
//! label, `index.html#browser=<uuid>` route, fixed title "浏览器", default
//! 1100×720 / minimum 640×360. Windows and Linux use a borderless custom title
//! bar drawn by the trusted shell; macOS keeps native traffic-light controls
//! with an overlay title bar like the main window.

use super::model::{BrowserError, ErrorCode};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub(crate) const BROWSER_WINDOW_TITLE: &str = "浏览器";
pub(crate) const DEFAULT_WIDTH: f64 = 1100.0;
pub(crate) const DEFAULT_HEIGHT: f64 = 720.0;
pub(crate) const MIN_WIDTH: f64 = 640.0;
pub(crate) const MIN_HEIGHT: f64 = 360.0;
pub(crate) const DETACHED_ROUTE: &str = "index.html#browser=";

fn window_error() -> BrowserError {
    BrowserError::new(ErrorCode::Unavailable, true).detail("window-create")
}

/// Build and show a detached browser window for `uuid`. Idempotent when the
/// window already exists.
pub(crate) fn create_browser_window(app: &AppHandle, uuid: &str) -> Result<(), BrowserError> {
    create_with_title(app, uuid, BROWSER_WINDOW_TITLE)
}
pub(crate) fn create_private_window(app: &AppHandle, uuid: &str) -> Result<(), BrowserError> {
    // Set before the renderer or any site has loaded, including the task
    // switcher and native accessibility tree on overlay-titlebar platforms.
    create_with_title(app, uuid, "Private browsing · 无痕浏览")
}
fn create_with_title(app: &AppHandle, uuid: &str, title: &str) -> Result<(), BrowserError> {
    let label = format!("browser-{uuid}");
    if app.get_webview_window(&label).is_some() {
        return Ok(());
    }
    let route = format!("{DETACHED_ROUTE}{uuid}");
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(route.into()))
        .title(title)
        .inner_size(DEFAULT_WIDTH, DEFAULT_HEIGHT)
        .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
        // Required on Linux/Windows for navigator.clipboard.writeText().
        .enable_clipboard_access();
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let builder = builder.decorations(false);
    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    let builder = crate::webview_environment::configure(app, builder);
    let builder = crate::qa_driver::configure(app, builder);
    let window = builder.build().map_err(|_| window_error())?;
    let app_for_events = app.clone();
    let label_for_events = label.clone();
    window.on_window_event(move |event| {
        handle_window_event(&app_for_events, &label_for_events, event);
    });
    crate::webview_recovery::install(&window);
    crate::windowing::thread_delivery::install_window_cleanup(&window);
    let _ = window.show();
    let _ = window.set_focus();
    Ok(())
}

/// Forward window events to the browser service (close-request merge-back and
/// destruction cleanup/recovery).
pub(crate) fn handle_window_event(app: &AppHandle, label: &str, event: &tauri::WindowEvent) {
    let Some(state) = app.try_state::<crate::state::AppState>() else {
        return;
    };
    let runtime = &state.core.browser;
    match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            if let Some(service) = runtime.peek_for(label) {
                service.on_close_requested(app, label, api);
            }
        }
        tauri::WindowEvent::Destroyed => {
            if let Some(service) = runtime.peek_for(label) {
                service.on_window_destroyed(app, label);
            }
            runtime.forget_window(label);
        }
        _ => {}
    }
}
