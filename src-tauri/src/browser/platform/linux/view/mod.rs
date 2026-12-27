//! Native `WebKitWebView` construction and signal wiring for the Linux driver.
//!
//! Every view is created with the profile's isolated `WebContext` (its own
//! `WebsiteDataManager` directories), a fresh `UserContentManager` with no
//! registered script message handlers and no injected user scripts, and a
//! restrictive `WebKitSettings` configuration. All security-relevant WebKit
//! signals are connected on the GTK main thread:
//!
//! | Signal | Behaviour |
//! |---|---|
//! | `decide-policy` (navigation) | only HTTP(S) non-reserved targets; blocks internal schemes and reserved addresses; reports external protocols; HTTP 4xx/5xx bodies still load |
//! | `decide-policy` (new window) | defers to `create`, which performs admission and always returns no widget |
//! | `decide-policy` (response) | blocks responses from reserved/app-internal endpoints (defense in depth for subresource requests) |
//! | `load-failed-with-tls-errors` | never ignored; emits `TLS_FAILED`, suppresses the duplicate generic failure |
//! | `load-failed` | maps cancelled/TLS/policy/timeout/transport to contract errors; proxy routes report `PROXY_FAILED` |
//! | `load-changed` / `uri` / `title` | main-frame events only (WebKitGTK WebView properties are main-frame); `LoadStarted` uses the action captured in `decide-policy` because `uri` is stale at `STARTED` |
//! | `create` | `NewWindowRequest` only for GET + user gesture + non-reserved HTTP(S) target-link requests; POST, non-GET, no-gesture, script/opener popups, redirects, external/reserved targets are blocked and explained |
//! | `permission-request` | deny all; emit `PermissionDenied { kind }` |
//! | `run-file-chooser` | cancel; emit `PermissionDenied { kind: "file-chooser" }` |
//! | `authenticate` | proxy 407 from the loopback forwarder is answered with the in-memory token; every other challenge is cancelled and reported |
//! | `context-menu` | keep the native WebKit content menu; only strip developer `InspectElement` (EXC-BROWSER-CONTENT) |
//! | `download-started` (context) | cancel the engine download immediately, then emit `DownloadRequested` with method/response metadata (accept the offer; Core/download handles non-GET) |
//! | `web-process-terminated` | emit `ProcessTerminated`; retry rebuilds the view |
//! | `key-press-event` | browser shortcut adapter (design §3.3); editing/IME/AltGr/Esc pass through |
//! | `found-text` / `failed-to-find-text` / `counted-matches` | `FindResult` updates |
//! | `destroy` | cleanup safety net when a widget is destroyed outside `destroy_view` |
//!
//! WebKitGTK 2.52 does not expose a main-frame flag on `WebKitNavigationAction`,
//! so navigation-action policy is frame-agnostic: unsafe targets are blocked in
//! every frame and the blocked-redirect error is reported by WebKit's own
//! `load-failed` (`POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE`).
//! Response policy therefore only emits a tab error when the blocked response
//! URL equals the view's current URI; other reserved subresource responses are
//! silently ignored.

//! Submodules: `network` owns navigation/response policy, load events,
//! URI/title/history observers and download interception; `admission` owns
//! new-window, permission, authentication, context-menu, termination and
//! destroy handlers; `input` owns the keyboard adapter and find controller.
//! This file constructs the WebView and wires the handlers together.

mod admission;
mod anonymous_save;
mod download;
mod fixture_link_trace;
mod input;
mod network;
mod popup_refusal;
mod resource_methods;
mod trusted_link;

pub(super) use download::{cancel_pending_downloads, connect_download_handler};
pub(super) use input::{clear_find, run_find};

use super::super::decide;
use super::PlatformInner;
use super::state::{ViewEntry, ViewRuntime};
use crate::browser::driver::ViewSpec;
use crate::browser::model::BrowserError;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::SettingsExt;
use webkit2gtk::*;

/// Build a native WebView for one tab, wire all signals and attach it to the
/// window's `GtkFixed` (hidden). The caller inserts the returned entry into the
/// main-thread state.
pub(super) fn build_view(
    inner: &Arc<PlatformInner>,
    context: &WebContext,
    spec: &ViewSpec,
    route_key: String,
) -> Result<ViewEntry, BrowserError> {
    // A dedicated UserContentManager per view: no script message handlers, no
    // user scripts, no host bridge. Remote pages therefore cannot reach Tauri
    // IPC, plugin APIs or any initialization script.
    let user_content_manager = UserContentManager::new();
    let web_view = WebView::builder()
        .web_context(context)
        .user_content_manager(&user_content_manager)
        .build();
    if let Some(settings) = webkit2gtk::WebViewExt::settings(&web_view) {
        configure_settings(&settings);
        let disabled = !settings.enables_webrtc();
        if !disabled {
            return Err(BrowserError::unavailable("webrtc-transport-unverified"));
        }
    } else {
        return Err(BrowserError::unavailable("view-settings-unverified"));
    }

    let zoom = decide::clamp_zoom(spec.zoom)?;
    let mut initial_runtime = ViewRuntime::new(&spec.window_label, zoom, spec.view_epoch);
    initial_runtime.document_guard.bind_download(
        inner.id,
        initial_runtime.view_id,
        &spec.tab_id,
        &spec.window_label,
        route_key,
    );
    let runtime = Rc::new(RefCell::new(initial_runtime));
    let intentional = Rc::new(std::cell::Cell::new(false));
    let retired = Rc::new(std::cell::Cell::new(false));
    let tab_id = spec.tab_id.clone();

    let qa_link = std::env::var("TAOMNI_QA_JAMMY_FIXTURE_LINK")
        .ok()
        .and_then(|marker| {
            let qa = inner
                .app()
                .is_some_and(|app| app.config().identifier == crate::QA_APP_ID);
            let private_job = std::env::var("TAOMNI_QA_PRIVATE_JAMMY_A11Y").as_deref() == Ok("1")
                && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
                && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted");
            fixture_link_trace::Tracker::from_marker(qa, private_job, &marker).map(Rc::new)
        });
    network::connect_policy(
        &web_view,
        inner,
        &tab_id,
        &runtime,
        &retired,
        qa_link.clone(),
    );
    network::connect_load_handlers(&web_view, inner, &tab_id, &runtime, &retired);
    network::connect_observers(&web_view, inner, &tab_id, &runtime, &retired);
    trusted_link::connect(&web_view, inner, &tab_id, &runtime, &retired);
    admission::connect_create(&web_view, inner, &tab_id, &runtime, &retired);
    admission::connect_permissions(&web_view, inner, &tab_id, &runtime, &retired);
    admission::connect_authenticate(&web_view, inner, &tab_id, &runtime, &retired);
    admission::connect_context_menu(&web_view);
    admission::connect_termination(&web_view, inner, &tab_id, &runtime, &retired, &intentional);
    input::connect_keyboard(&web_view, inner, &tab_id, &runtime, &retired);
    input::connect_find(&web_view, inner, &tab_id, &runtime, &retired);
    super::leave_probe::connect_leave_probe(&web_view, &tab_id);
    admission::connect_destroy(&web_view, inner, &tab_id, &retired, &intentional);

    // GTK owns the tooltip. Use a native hit-test, never page text or injected
    // JS. Display an HTTP(S) origin only, not a path, query, userinfo or title.
    let hover_runtime = runtime.clone();
    let hover_retired = retired.clone();
    let hover_link = qa_link.clone();
    web_view.connect_mouse_target_changed(move |view, hit, _| {
        let uri = super::state::live_document_epoch(&hover_runtime, &hover_retired)
            .and_then(|_| hit.link_uri());
        if let Some(trace) = hover_link.as_ref()
            && uri.is_some()
        {
            fixture_link_trace::log(trace.hover(
                view.uri().as_deref(),
                uri.as_deref(),
                view.is_mapped(),
            ));
        }
        let origin = uri.and_then(|uri| crate::browser::policy::hover_origin(&uri));
        view.set_tooltip_text(origin.as_deref());
    });
    if let Some(trace) = qa_link {
        let current = runtime.clone();
        let gone = retired.clone();
        web_view.connect_load_changed(move |view, event| {
            if event == LoadEvent::Finished
                && super::state::live_document_epoch(&current, &gone).is_some()
            {
                fixture_link_trace::log(trace.finished(view.uri().as_deref(), view.is_mapped()));
            }
        });
    }
    web_view.connect_load_changed(|view, event| {
        if event == LoadEvent::Started {
            view.set_tooltip_text(None);
        }
    });
    web_view.set_zoom_level(zoom);
    web_view.set_size_request(1, 1);
    web_view.set_no_show_all(true);
    web_view.hide();
    if let Ok(key) = inner.view_keys.lock() {
        let mut keys = key;
        keys.insert(web_view.as_ptr() as usize, tab_id.clone());
    }
    Ok(ViewEntry {
        view: web_view,
        runtime,
        intentional,
        retired,
    })
}

#[allow(deprecated)]
fn configure_settings(settings: &Settings) {
    // No devtools/inspector, no plugins, no Java applets.
    settings.set_enable_developer_extras(false);
    settings.set_enable_plugins(false);
    settings.set_enable_java(false);
    settings.set_enable_javascript(true);
    settings.set_enable_javascript_markup(true);
    // WebRTC and media capture can bypass an HTTP proxy (UDP/STUN) and are not
    // part of the browser feature set; device permissions are denied anyway.
    settings.set_enable_webrtc(false);
    settings.set_enable_media_stream(false);
    settings.set_enable_dns_prefetching(false);
    settings.set_enable_hyperlink_auditing(false);
    settings.set_enable_write_console_messages_to_stdout(false);
    // Keep WebKit's `create` signal reachable for scripted `window.open` so
    // the driver can block it with an explicit `popup` notice instead of
    // silently dropping it (design §3.2; QA `/popup` fixture). Admission still
    // rejects every script-initiated (`NavigationType::Other`) window.
    settings.set_javascript_can_open_windows_automatically(true);
    settings.set_javascript_can_access_clipboard(false);
    settings.set_allow_top_navigation_to_data_urls(false);
    settings.set_allow_modal_dialogs(true);
    settings.set_enable_page_cache(true);
    settings.set_enable_html5_database(true);
    settings.set_enable_html5_local_storage(true);
    settings.set_media_playback_requires_user_gesture(true);
    settings.set_enable_mediasource(true);
    settings.set_enable_webgl(true);
    settings.set_enable_smooth_scrolling(true);
    settings.set_enable_back_forward_navigation_gestures(true);
    settings.set_enable_fullscreen(true);
}
