//! Only a native owner reservation can create an offline HTML receiver.
//! The URL contains the random window suffix, never a file or capability.
use super::{AppHandle, Failure, Lease, Manager, Owner, Version, WebviewWindow, denied};
use crate::windowing::origin::{local_origin_allowed, main_shell_allowed};
use tauri::{WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};

fn route_matches(label: &str, url: &url::Url) -> bool {
    let Some(id) = label.strip_prefix("html-preview-") else {
        return false;
    };
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && matches!(url.path(), "/" | "/index.html")
        && url.query().is_none()
        && url.fragment().and_then(|s| s.strip_prefix("html-preview=")) == Some(id)
}

fn authenticated(app: &AppHandle, window: &WebviewWindow, registered: bool) -> bool {
    app.get_webview_window(window.label()).is_some()
        && (main_shell_allowed(app, window)
            || (registered
                && local_origin_allowed(app, window)
                && window
                    .url()
                    .is_ok_and(|url| route_matches(window.label(), &url))))
}

pub(super) fn allowed(app: &AppHandle, window: &WebviewWindow, owner: &Owner) -> bool {
    authenticated(app, window, owner.permits_detached_window(window.label()))
}

pub(super) fn vault_status(
    app: &AppHandle,
    window: &WebviewWindow,
    owner: &Owner,
) -> Result<super::VaultStatus, Failure> {
    let status = owner
        .vault_status(window.label())
        .map_err(|_| denied("preview-window"))?;
    if !authenticated(app, window, true) {
        return Err(denied("preview-window"));
    }
    Ok(status)
}

pub(super) fn confirm_cover(
    app: &AppHandle,
    window: &WebviewWindow,
    owner: &Owner,
    epoch: u64,
) -> Result<(), Failure> {
    let status = vault_status(app, window, owner)?;
    if !status.covered || status.epoch != epoch || window.show().is_err() {
        return Err(denied("preview-cover"));
    }
    if let Err(error) = owner.confirm_cover(window.label(), epoch) {
        // A newer lock can race a platform show. Never leave the old
        // acknowledgement in charge of visibility for that transition.
        if owner
            .vault_status(window.label())
            .is_ok_and(|current| current.covered)
        {
            let _ = window.hide();
        }
        return Err(error.into());
    }
    Ok(())
}

pub(super) fn show(window: &WebviewWindow, owner: &Owner) -> bool {
    let allowed = || {
        window.label() == "main"
            || owner
                .vault_status(window.label())
                .is_ok_and(|status| !status.locked && !status.covered)
    };
    if !allowed() {
        return false;
    }
    let shown = window
        .is_minimized()
        .is_ok_and(|minimized| !minimized || window.unminimize().is_ok())
        && window.show().is_ok()
        && window.set_focus().is_ok();
    if !allowed() {
        if owner
            .vault_status(window.label())
            .is_ok_and(|current| current.covered)
        {
            let _ = window.hide();
        }
        return false;
    }
    shown
}

pub(super) async fn detach(
    app: &AppHandle,
    owner: &Owner,
    from: Lease,
    documents: Vec<Version>,
    active_id: String,
) -> Result<(), Failure> {
    let pending = owner.prepare_detach(&from, documents, active_id)?;
    let id = pending
        .label
        .strip_prefix("html-preview-")
        .ok_or_else(|| denied("transfer-target"))?;
    let route = format!("index.html#html-preview={id}");
    let builder = WebviewWindowBuilder::new(app, &pending.label, WebviewUrl::App(route.into()))
        .title("HTML")
        .visible(false)
        .inner_size(1100.0, 720.0)
        .min_inner_size(640.0, 360.0)
        .on_new_window(|_, _| NewWindowResponse::Deny);
    #[cfg(any(windows, target_os = "linux"))]
    let builder = builder.decorations(false);
    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    let builder = crate::webview_environment::configure(app, builder);
    let builder = crate::qa_driver::configure(app, builder);
    let window = builder.build().map_err(|_| Failure {
        code: "UNAVAILABLE",
        detail_id: "transfer-create",
        retryable: true,
    })?;
    crate::webview_recovery::install(&window);
    if let Err(error) = pending.wait().await {
        let _ = window.destroy();
        return Err(error.into());
    }
    Ok(())
}

/// Only the main WebView may claim this reservation. The event contains a
/// one-use identifier, never a path, capability, decision or selected target.
pub(super) async fn return_to_main(
    app: &AppHandle,
    owner: &std::sync::Arc<Owner>,
    from: Lease,
    documents: Vec<Version>,
    active_id: String,
) -> Result<(), Failure> {
    use tauri::{Emitter, EventTarget};
    if !from.label.starts_with("html-preview-") {
        return Err(denied("transfer-source"));
    }
    let main = app
        .get_webview_window("main")
        .filter(|window| main_shell_allowed(app, window))
        .ok_or_else(|| denied("transfer-target"))?;
    let super::Reply::Attached(lease) = super::attach(app, &main, owner)? else {
        return Err(denied("transfer-target"));
    };
    let pending = owner.prepare_return(&from, &lease, documents, active_id)?;
    app.emit_to(
        EventTarget::labeled(&pending.label),
        "viewer-local-html-return",
        &pending.notice,
    )
    .map_err(|_| denied("transfer-target"))?;
    pending.wait().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_local_route_can_match_a_reserved_label() {
        let id = "ab".repeat(16);
        let label = format!("html-preview-{id}");
        let valid = format!("http://tauri.localhost/index.html#html-preview={id}");
        let route = url::Url::parse(&valid).unwrap();
        assert!(route_matches(&label, &route));
        for wrong in ["browser-1", "plugin-mail", "html-preview-", "main"] {
            assert!(!route_matches(wrong, &route));
        }
        for value in [
            valid.replace("index.html", "extra.html"),
            valid.replace("#", "?file=other#"),
            valid.replace(&id, &"00".repeat(16)),
            valid.replace("html-preview=", "browser="),
            format!("{valid}&file=other"),
        ] {
            assert!(!route_matches(&label, &url::Url::parse(&value).unwrap()));
        }
    }
}
