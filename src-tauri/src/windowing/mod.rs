//! Generic detached-session OS window builder.
//!
//! The original SFTP detach feature used a dedicated
//! `filebrowser::open_sftp_window` command. We now serve every kind of
//! detached session (sftp, rdp, vnc, terminal, database) through a single
//! `open_detached_window` command that carries a `kind` argument and
//! constructs the window label / URL fragment accordingly.
//!
//! The frontend handoff layer
//! (`src/lib/detachedSession.ts` + `DetachedSessionWindow` / tool-window
//! routes) is the source of truth for which `kind` strings are valid.
//! Supported kinds: sftp, rdp, vnc, terminal, database, notes, plugin,
//! browser. Anything else lands in the catch-all error branch below.

pub(crate) mod live_window;
pub(crate) mod origin;
pub(crate) mod pending_approvals;
pub(crate) mod thread_delivery;

use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, utils::config::Color,
};

/// Default size for a detached window, picked per kind. RDP/VNC need
/// more breathing room than a shell.
fn default_size(kind: &str) -> (f64, f64, f64, f64) {
    match kind {
        "rdp" | "vnc" => (1280.0, 800.0, 800.0, 480.0),
        "terminal" => (1024.0, 680.0, 640.0, 360.0),
        "database" => (1280.0, 820.0, 780.0, 480.0),
        "notes" => (260.0, 320.0, 220.0, 220.0),
        // Contract §2: detached browser window defaults to 1100×720 with a
        // 640×360 minimum (the same values the catch-all used, kept explicit).
        "browser" => (1100.0, 720.0, 640.0, 360.0),
        // SFTP keeps its historical default so existing user layouts
        // don't shift after the migration.
        "sftp" => (1200.0, 760.0, 720.0, 420.0),
        _ => (1100.0, 720.0, 640.0, 360.0),
    }
}

fn label_for(kind: &str, session_id: &str) -> String {
    let safe: String = session_id
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    format!("{}-{}", kind, safe)
}

fn validate_kind(kind: &str) -> Result<(), String> {
    match kind {
        "sftp" | "rdp" | "vnc" | "terminal" | "database" | "notes" | "plugin" | "browser" => Ok(()),
        other => Err(format!("unsupported detached window kind: {}", other)),
    }
}

/// Window title for a detached window. Browser windows always use the fixed
/// title「浏览器」(contract §2); the caller-supplied title is ignored.
fn resolved_title(kind: &str, session_id: &str, title: Option<String>) -> String {
    if kind == "browser" {
        return "浏览器".to_string();
    }
    title.unwrap_or_else(|| match kind {
        "sftp" => format!("SFTP — {}", session_id),
        "rdp" => format!("RDP — {}", session_id),
        "vnc" => format!("VNC — {}", session_id),
        "terminal" => format!("Terminal — {}", session_id),
        "database" => format!("Database — {}", session_id),
        "notes" => "便签".to_string(),
        _ => session_id.to_string(),
    })
}

/// Build (or focus) a detached-session window for `(kind, session_id)`.
///
/// The frontend writes credentials to localStorage *before* invoking so
/// the new window can pick them up via `consumeDetachedHandoff`. If the
/// label already exists (re-clicking Detach for the same tab) we just
/// focus the existing window instead of duplicating it.
#[tauri::command]
pub async fn open_detached_window(
    app_handle: AppHandle,
    sender: WebviewWindow,
    kind: String,
    session_id: String,
    link_tab: Option<crate::links::detached::LinkTab>,
    title: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
) -> Result<(), String> {
    validate_kind(&kind)?;
    if let Some(tab) = &link_tab {
        tab.check_opener(&app_handle, &sender, &kind, &session_id)?;
    }
    let label = label_for(&kind, &session_id);
    if let Some(existing) = app_handle.get_webview_window(&label) {
        if let Some(tab) = &link_tab {
            tab.check_existing(&existing)?;
        }
        if kind == "notes" {
            let _ = existing.set_always_on_top(true);
            let _ = existing.set_background_color(Some(Color(0, 0, 0, 0)));
        }
        let _ = existing.set_focus();
        return Ok(());
    }

    // Path fragment routing matches the SFTP precedent: WebviewUrl::App
    // wraps a PathBuf and Tauri does NOT percent-encode the fragment,
    // so we can safely round-trip a session id with non-URL-safe chars.
    let path_str = format!("index.html#{}={}", kind, session_id);
    log::info!(
        "Opening detached window kind={} label={} path={}",
        kind,
        label,
        path_str
    );
    let url = WebviewUrl::App(std::path::PathBuf::from(path_str));
    let resolved_title = resolved_title(&kind, &session_id, title);
    let (default_w, default_h, min_w, min_h) = default_size(&kind);
    let final_w = width.unwrap_or(default_w);
    let final_h = height.unwrap_or(default_h);
    let builder = crate::webview_environment::configure(
        &app_handle,
        WebviewWindowBuilder::new(&app_handle, &label, url),
    )
    .title(&resolved_title)
    .inner_size(final_w, final_h)
    .min_inner_size(min_w, min_h)
    .resizable(true)
    .enable_clipboard_access();

    let builder = match (x, y) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
            builder.position(x.max(0.0), y.max(0.0))
        }
        _ => builder,
    };

    let builder = if kind == "notes" {
        let builder = builder
            .decorations(false)
            .always_on_top(true)
            .shadow(true)
            .background_color(Color(0, 0, 0, 0));
        #[cfg(not(target_os = "macos"))]
        let builder = builder.transparent(true);
        builder
    } else {
        builder
    };

    // Browser windows follow the same chrome contract as Core's own
    // `browser/windowing.rs`: borderless custom titlebar on Windows/Linux,
    // native traffic lights with an overlay titlebar on macOS. The trusted
    // shell window itself must not mint new Tauri windows (remote pages render
    // in native WebKit views and are admitted by the driver, not Tauri).
    let builder = if kind == "browser" {
        #[cfg(target_os = "macos")]
        let builder = builder
            .decorations(true)
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.decorations(false);
        let builder = crate::qa_driver::configure(&app_handle, builder);
        builder.on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Deny)
    } else {
        builder
    };

    // Keep the SFTP-precedent platform tweak: on Windows we let the
    // webview's HTML5 dragstart/over/drop events fire normally. Linux
    // and macOS keep Tauri file-drop enabled because it provides
    // absolute paths the SFTP/terminal panes consume.
    #[cfg(windows)]
    let builder = builder.disable_drag_drop_handler();

    let window = builder
        .build()
        .map_err(|e| format!("failed to open detached window: {}", e))?;
    if let Some(tab) = link_tab {
        window.resources_table().add(tab);
    }
    crate::webview_recovery::install(&window);
    // Drop this window's approval/terminal routing as soon as it is destroyed,
    // so a later event broadcasts instead of being delivered into the void.
    thread_delivery::install_window_cleanup(&window);
    Ok(())
}

/// Close the webview that invoked the command.
///
/// The detached-session restore flow uses this instead of the JS window API so
/// it is not affected by frontend window permission or close-request lifecycle
/// quirks. `destroy` avoids dispatching another close-request reattach pass.
#[tauri::command]
pub async fn close_current_detached_window(window: WebviewWindow) -> Result<(), String> {
    window
        .destroy()
        .map_err(|e| format!("failed to close detached window: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_sizes_keep_existing_kinds_and_add_browser() {
        assert_eq!(default_size("browser"), (1100.0, 720.0, 640.0, 360.0));
        assert_eq!(default_size("rdp"), (1280.0, 800.0, 800.0, 480.0));
        assert_eq!(default_size("vnc"), (1280.0, 800.0, 800.0, 480.0));
        assert_eq!(default_size("terminal"), (1024.0, 680.0, 640.0, 360.0));
        assert_eq!(default_size("database"), (1280.0, 820.0, 780.0, 480.0));
        assert_eq!(default_size("notes"), (260.0, 320.0, 220.0, 220.0));
        assert_eq!(default_size("sftp"), (1200.0, 760.0, 720.0, 420.0));
        assert_eq!(default_size("plugin"), (1100.0, 720.0, 640.0, 360.0));
    }

    #[test]
    fn detached_kind_validation_allows_browser_without_widening_other_kinds() {
        for kind in [
            "sftp", "rdp", "vnc", "terminal", "database", "notes", "plugin", "browser",
        ] {
            assert!(validate_kind(kind).is_ok(), "{kind}");
        }
        for kind in ["browser-window", "browser_", "unknown", ""] {
            assert!(validate_kind(kind).is_err(), "{kind}");
        }
    }

    #[test]
    fn browser_title_is_fixed_and_other_titles_are_preserved() {
        assert_eq!(
            resolved_title("browser", "abc-123", Some("caller title".into())),
            "浏览器"
        );
        assert_eq!(resolved_title("browser", "abc-123", None), "浏览器");
        assert_eq!(
            resolved_title("terminal", "s1", Some("custom".into())),
            "custom"
        );
        assert_eq!(resolved_title("terminal", "s1", None), "Terminal — s1");
        assert_eq!(resolved_title("notes", "n1", None), "便签");
        assert_eq!(resolved_title("sftp", "x_1", None), "SFTP — x_1");
    }

    #[test]
    fn label_and_route_rules_match_the_browser_contract() {
        assert_eq!(
            label_for("browser", "7b0c9a1e-2f3d"),
            "browser-7b0c9a1e-2f3d"
        );
        assert_eq!(label_for("sftp", "sess_1"), "sftp-sess-1");
    }
}
