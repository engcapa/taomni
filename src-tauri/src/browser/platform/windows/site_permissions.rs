//! WebView2's own permission args identify the requester. Never substitute
//! the address bar for that evidence, or let WebView2 persist a second grant.
use super::{PlatformInner, admission, handlers::take_uri, state, view};
use crate::browser::{driver::DriverEvent, site_pending};
use std::sync::Arc;
use taomni_browser_routing::site_permissions::{Capability, Key};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::Interface;

pub(super) fn request(
    inner: &Arc<PlatformInner>,
    tab: &str,
    sender: &ICoreWebView2,
    args: &ICoreWebView2PermissionRequestedEventArgs,
) -> bool {
    let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
    if unsafe { args.PermissionKind(&mut kind) }.is_err() {
        return false;
    }
    let kind = admission::permission_kind(kind);
    // Never let passive load/timer requests open host permission prompts.
    if !super::handlers::bool_arg(|p| unsafe { args.IsUserInitiated(p) }) {
        return false;
    }
    // Media capture can expose additional network/interface information; do
    // not enable it while this runtime lacks independently enforced RTC-off.
    if !matches!(
        kind,
        "geolocation" | "notifications" | "clipboard-read" | "automatic-downloads" | "autoplay"
    ) {
        return false;
    }
    let Some(cap) = Capability::parse(kind) else {
        return false;
    };
    let Ok(key) = Key::at(&take_uri(|p| unsafe { args.Uri(p) }), cap.clone()) else {
        return false;
    };
    let origin = key.origin;
    if Key::at(&view::current_uri(sender), cap.clone())
        .ok()
        .is_none_or(|k| k.origin != origin)
    {
        return false;
    }
    let Some(app) = inner.app() else { return false };
    let Ok(route) = inner.route_key() else {
        return false;
    };
    if inner.is_blocked() {
        return false;
    }
    let Some((window, identity)) = state::with_view(inner.id, tab, |v| {
        if v.webview.as_raw() != sender.as_raw()
            || v.runtime.crashed
            || v.runtime.document_guard.quarantined()
        {
            return None;
        }
        Some((
            v.window_label.clone(),
            v.runtime
                .navigation
                .committed_document_identity(v.runtime.view_epoch)?,
        ))
    })
    .flatten() else {
        return false;
    };
    let Ok(v3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() else {
        return false;
    };
    if unsafe { v3.SetSavesInProfile(false) }.is_err() {
        return false;
    }
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        return false;
    };
    let owner = inner.clone();
    let source = tab.to_owned();
    let w = window.clone();
    let o = origin.clone();
    let controller = sender.clone();
    let args = args.clone();
    let id = site_pending::track(
        app,
        window.clone(),
        Box::new(move |allow| {
            let live = !owner.is_blocked()
                && owner.route_key().ok().as_ref() == Some(&route)
                && state::with_view(owner.id, &source, |v| {
                    v.webview.as_raw() == controller.as_raw()
                        && v.window_label == w
                        && !v.runtime.crashed
                        && !v.runtime.document_guard.quarantined()
                        && v.runtime
                            .navigation
                            .committed_document_identity(v.runtime.view_epoch)
                            == Some(identity)
                }) == Some(true)
                && Key::at(&view::current_uri(&controller), cap).is_ok_and(|k| k.origin == o);
            let state = if live && allow {
                COREWEBVIEW2_PERMISSION_STATE_ALLOW
            } else {
                COREWEBVIEW2_PERMISSION_STATE_DENY
            };
            let set = unsafe { args.SetState(state) }.is_ok();
            let completed = unsafe { deferral.Complete() }.is_ok();
            set && completed && live
        }),
    );
    if let Some(request) = id {
        inner.emit_view(
            identity.0,
            DriverEvent::SitePermission {
                tab_id: tab.into(),
                window,
                request,
                origin,
                kind: kind.into(),
            },
        );
    }
    // The handler's default is deny. Even pool saturation consumed and denied
    // the original deferral; do not resolve it a second time.
    true
}
