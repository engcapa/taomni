//! New-window admission, permission denial, authentication, native context
//! menu exception, process termination and destroy cleanup.

use super::super::super::decide::{self, NewWindowAction, NewWindowVerdict, WindowNavType};
use super::super::PlatformInner;
use super::super::state::{ViewRuntime, emit_event, with_state};
use crate::browser::driver::DriverEvent;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::*;

// ---------------------------------------------------------------------------
// New windows
// ---------------------------------------------------------------------------

pub(super) fn connect_create(web_view: &WebView, inner: &Arc<PlatformInner>, tab_id: &str) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    web_view.connect_create(move |_view, action| {
        handle_create(&inner, &tab_id, action);
        None
    });
}

/// WebKitGTK's `is_redirect` accessor takes `&mut` in the safe binding even
/// though it does not mutate; for the borrowed action in `create` we call the C
/// function directly.
fn navigation_is_redirect(action: &NavigationAction) -> bool {
    // `is_redirect` does not mutate; the safe binding only exposes a `&mut`
    // receiver. Boxed `as_ptr()` gives the owned pointer the C API expects.
    unsafe { webkit2gtk::ffi::webkit_navigation_action_is_redirect(action.as_ptr()) != 0 }
}

fn handle_create(inner: &Arc<PlatformInner>, tab_id: &str, action: &NavigationAction) {
    let request = action.request();
    let uri = request
        .as_ref()
        .and_then(|request| request.uri())
        .map(|value| value.to_string())
        .unwrap_or_default();
    let method = request
        .as_ref()
        .and_then(|request| request.http_method())
        .map(|value| value.to_ascii_uppercase())
        .unwrap_or_else(|| "GET".to_string());
    let nav_type = match action.navigation_type() {
        NavigationType::LinkClicked => WindowNavType::Link,
        NavigationType::FormSubmitted | NavigationType::FormResubmitted => WindowNavType::Form,
        _ => WindowNavType::Other,
    };
    let verdict = decide::classify_new_window(&NewWindowAction {
        uri,
        method,
        user_gesture: action.is_user_gesture(),
        is_redirect: navigation_is_redirect(action),
        nav_type,
    });
    match verdict {
        NewWindowVerdict::Request {
            url,
            method,
            user_gesture,
        } => emit_event(
            inner,
            DriverEvent::NewWindowRequest {
                tab_id: tab_id.to_string(),
                url,
                method,
                user_gesture,
                // Only link/form requests reach this branch (script-initiated
                // `window.open` is classified as opener-dependent and blocked),
                // so the request does not depend on `window.opener`.
                opener: false,
            },
        ),
        NewWindowVerdict::External { scheme } => emit_event(
            inner,
            DriverEvent::ExternalProtocol {
                tab_id: tab_id.to_string(),
                scheme,
            },
        ),
        NewWindowVerdict::Blocked { url, reason } => emit_event(
            inner,
            DriverEvent::NewWindowBlocked {
                tab_id: tab_id.to_string(),
                url,
                reason: reason.to_string(),
            },
        ),
    }
}

// ---------------------------------------------------------------------------
// Permissions, authentication, menus, termination
// ---------------------------------------------------------------------------

#[allow(deprecated)]
fn permission_kind(request: &PermissionRequest) -> &'static str {
    if let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() {
        return match (media.is_for_audio_device(), media.is_for_video_device()) {
            (true, true) => "camera-microphone",
            (false, true) => "camera",
            (true, false) => "microphone",
            _ => "media",
        };
    }
    if request.is::<GeolocationPermissionRequest>() {
        return "geolocation";
    }
    if request.is::<NotificationPermissionRequest>() {
        return "notifications";
    }
    if request.is::<PointerLockPermissionRequest>() {
        return "pointer-lock";
    }
    if request.is::<WebsiteDataAccessPermissionRequest>() {
        return "website-data-access";
    }
    if request.is::<DeviceInfoPermissionRequest>() {
        return "device-info";
    }
    if request.is::<MediaKeySystemPermissionRequest>() {
        return "media-key-system";
    }
    if request.is::<InstallMissingMediaPluginsPermissionRequest>() {
        return "media-plugins";
    }
    "permission"
}

pub(super) fn connect_permissions(web_view: &WebView, inner: &Arc<PlatformInner>, tab_id: &str) {
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        web_view.connect_permission_request(move |_view, request| {
            let kind = permission_kind(request);
            request.deny();
            emit_event(
                &inner,
                DriverEvent::PermissionDenied {
                    tab_id: tab_id.clone(),
                    kind: kind.to_string(),
                },
            );
            true
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        web_view.connect_run_file_chooser(move |_view, request| {
            // File uploads need a real user gesture bound to a system chooser;
            // this first version denies all chooser requests and explains it.
            request.cancel();
            emit_event(
                &inner,
                DriverEvent::PermissionDenied {
                    tab_id: tab_id.clone(),
                    kind: "file-chooser".to_string(),
                },
            );
            true
        });
    }
}

pub(super) fn connect_authenticate(web_view: &WebView, inner: &Arc<PlatformInner>, tab_id: &str) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    web_view.connect_authenticate(move |_view, request| {
        super::super::state::handle_authenticate(&inner, &tab_id, request)
    });
}

pub(super) fn connect_context_menu(web_view: &WebView) {
    // EXC-BROWSER-CONTENT: the native WebKit content menu is kept on purpose.
    // Its dangerous-looking entries are safe because they route through the
    // driver's admission: "Open Link/Image/Video/Audio in New Window" goes
    // through `create` (GET + gesture -> NewWindowRequest, otherwise blocked),
    // "Download Link/Image/Video/Audio to Disk" goes through `download-started`
    // (cancelled and offered to Core), "Copy Link/Image Address" only copies an
    // explicitly selected address, and "Back/Forward/Reload" are ordinary
    // admitted navigations. Devtools "Inspect Element" is stripped here and is
    // also unavailable because developer extras are disabled. Alternative
    // entries for the same actions live in the trusted More menu/toolbar.
    web_view.connect_context_menu(move |_view, menu, _event, _hit| {
        let items = menu.items();
        for item in items {
            if matches!(item.stock_action(), ContextMenuAction::InspectElement) {
                menu.remove(&item);
            }
        }
        false
    });
}

pub(super) fn connect_termination(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    intentional: &Rc<std::cell::Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let runtime = runtime.clone();
    let intentional = intentional.clone();
    web_view.connect_web_process_terminated(move |_view, reason| {
        if intentional.get() {
            return;
        }
        match reason {
            WebProcessTerminationReason::Crashed
            | WebProcessTerminationReason::ExceededMemoryLimit => {
                runtime.borrow_mut().crashed = true;
                emit_event(
                    &inner,
                    DriverEvent::ProcessTerminated {
                        tab_id: tab_id.clone(),
                    },
                );
            }
            _ => {}
        }
    });
}

pub(super) fn connect_destroy(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    intentional: &Rc<std::cell::Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let intentional = intentional.clone();
    web_view.connect_destroy(move |view| {
        if intentional.get() {
            return;
        }
        let removed = with_state(inner.id, |state| {
            state.take_view_if_same(&inner, &tab_id, view)
        });
        drop(removed);
    });
}
