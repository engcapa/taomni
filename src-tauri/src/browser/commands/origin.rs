//! Admission of trusted host windows; no browser commands or renderer identities are accepted here.
use super::*;

/// Only the local application origin may call browser IPC. Remote pages never
/// run in a Tauri webview; this additionally rejects remote/content origins.
pub(crate) fn application_origin_allowed(url: &url::Url, dev: Option<&url::Url>) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let packaged = url.port().is_none()
        && matches!(
            (url.scheme(), url.host_str()),
            ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
        );
    packaged
        || dev.is_some_and(|dev| {
            matches!(dev.scheme(), "http" | "https") && url.origin() == dev.origin()
        })
}

pub(crate) fn local_origin_allowed(app: &AppHandle, window: &WebviewWindow) -> bool {
    let Ok(url) = window.url() else {
        return false;
    };
    let dev = if cfg!(debug_assertions) {
        app.config().build.dev_url.as_ref()
    } else {
        None
    };
    application_origin_allowed(&url, dev)
}

pub(crate) fn main_shell_allowed(app: &AppHandle, window: &WebviewWindow) -> bool {
    window.label() == "main" && local_origin_allowed(app, window)
}

/// Trusted shell window (`main`, `plugin-*`, `browser-*`) on the local origin.
pub(super) fn link_caller(app: &AppHandle, window: &WebviewWindow) -> Result<String, BrowserError> {
    let label = window.label().to_string();
    if !is_trusted_shell_label(&label) {
        return Err(policy("untrusted-window"));
    }
    if !local_origin_allowed(app, window) {
        return Err(policy("untrusted-origin"));
    }
    if app.get_webview_window(&label).is_none() {
        return Err(stale("window"));
    }
    Ok(label)
}

/// Detached plugin windows may route web links and scoped attachment grants,
/// but not manage browser data.
pub(crate) fn control_shell_label(label: &str) -> bool {
    label == "main" || crate::browser::session::is_detached_label(label)
}

pub(super) fn trusted_shell(
    app: &AppHandle,
    window: &WebviewWindow,
) -> Result<String, BrowserError> {
    let label = link_caller(app, window)?;
    if !control_shell_label(&label) {
        return Err(policy("untrusted-window"));
    }
    Ok(label)
}

/// A window that may hold a browser mount/lease: the main window or one of the
/// detached `browser-*` windows.
pub(super) fn browser_mount_window(
    app: &AppHandle,
    window: &WebviewWindow,
) -> Result<String, BrowserError> {
    let label = trusted_shell(app, window)?;
    if label != "main" && !label.starts_with("browser-") {
        return Err(policy("untrusted-window"));
    }
    Ok(label)
}
