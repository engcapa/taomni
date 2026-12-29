//! Admission of trusted host windows; no browser commands or renderer identities are accepted here.
use super::*;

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

/// Detached plugin windows may route web links. They cannot issue local
/// preview grants or manage browser data.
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
