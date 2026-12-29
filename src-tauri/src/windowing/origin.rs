//! Shared admission checks for trusted application windows.
//!
//! Keep origin validation independent of optional feature runtimes.
//! A window label alone is not proof of a trusted local application document.

use tauri::{AppHandle, WebviewWindow};

/// Only a packaged local application origin or the exact configured debug origin is trusted.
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

fn main_shell_label_allowed(label: &str) -> bool {
    label == "main"
}

pub(crate) fn main_shell_allowed(app: &AppHandle, window: &WebviewWindow) -> bool {
    main_shell_label_allowed(window.label()) && local_origin_allowed(app, window)
}

/// Only the application shell may initiate a process-wide exit from IPC.
/// The document approval is a separate check and never grants window authority.
pub(crate) fn require_lifecycle_owner(
    app: &AppHandle,
    window: &WebviewWindow,
) -> Result<(), String> {
    if main_shell_allowed(app, window) {
        Ok(())
    } else {
        Err("application-control-denied".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_origin_and_exact_configured_dev_origin_only() {
        let dev = url::Url::parse("http://localhost:1980").unwrap();
        for allowed in [
            "tauri://localhost/index.html",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/",
        ] {
            assert!(application_origin_allowed(
                &url::Url::parse(allowed).unwrap(),
                None
            ));
        }
        for denied in [
            "https://localhost/",
            "http://localhost:1981/",
            "https://tauri.localhost.evil/",
            "https://tauri.localhost:3000/",
            "http://user@tauri.localhost/",
            "https://127.0.0.1:1980/",
            "file:///index.html",
            "about:blank",
            "http://user:password@localhost:1980/",
        ] {
            assert!(!application_origin_allowed(
                &url::Url::parse(denied).unwrap(),
                Some(&dev)
            ));
        }
        assert!(application_origin_allowed(
            &url::Url::parse("http://localhost:1980/index.html").unwrap(),
            Some(&dev)
        ));
        assert!(!application_origin_allowed(&dev, None));
    }

    #[test]
    fn global_settings_write_requires_the_exact_main_window_label() {
        assert!(main_shell_label_allowed("main"));
        for denied in [
            "",
            "Main",
            "main-detached",
            "html-preview-1234567890abcdef1234567890abcdef",
            "screenshot-overlay",
            "plugin-example",
            "browser-example",
        ] {
            assert!(!main_shell_label_allowed(denied), "{denied}");
        }
    }
}
