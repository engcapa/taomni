//! New-window admission, permission denial, authentication, native context
//! menu exception, process termination and destroy cleanup.

use super::super::super::decide::{self, NewWindowAction, NewWindowVerdict, WindowNavType};
use super::super::PlatformInner;
use super::super::state::{
    ViewRuntime, emit_view_event, live_document_epoch, live_view_epoch, with_state,
};
use crate::browser::driver::DriverEvent;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::*;

// ---------------------------------------------------------------------------
// New windows
// ---------------------------------------------------------------------------

pub(super) fn connect_create(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let runtime = runtime.clone();
    let retired = retired.clone();
    web_view.connect_create(move |_view, action| {
        if let Some(view_epoch) = live_document_epoch(&runtime, &retired) {
            handle_create(&inner, &tab_id, action, view_epoch, &runtime);
        }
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

fn handle_create(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    action: &NavigationAction,
    view_epoch: u64,
    runtime: &Rc<RefCell<ViewRuntime>>,
) {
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
        .unwrap_or_default();
    let nav_type = match action.navigation_type() {
        NavigationType::LinkClicked => WindowNavType::Link,
        NavigationType::FormSubmitted | NavigationType::FormResubmitted => WindowNavType::Form,
        _ => WindowNavType::Other,
    };
    let site = request
        .as_ref()
        .and_then(|r| r.http_headers())
        .and_then(|h| h.one("Sec-Fetch-Site"));
    let source = taomni_browser_routing::address_space::native_same_origin(site.as_deref(), &uri);
    if matches!(
        decide::scoped_navigation(
            &uri,
            Some(&runtime.borrow().document_guard.development_origin),
            source,
            false
        ),
        decide::NavigationVerdict::Blocked {
            kind: "local-address-scope",
            ..
        }
    ) {
        emit_view_event(
            inner,
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab_id.to_string(),
                kind: "local-address-scope".into(),
            },
        );
        return;
    }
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
        } => emit_view_event(
            inner,
            view_epoch,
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
        NewWindowVerdict::External { scheme } => emit_view_event(
            inner,
            view_epoch,
            DriverEvent::ExternalProtocol {
                tab_id: tab_id.to_string(),
                scheme,
            },
        ),
        NewWindowVerdict::Blocked { url, reason } => emit_view_event(
            inner,
            view_epoch,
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

pub(super) fn connect_permissions(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) {
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_permission_request(move |_view, request| {
            let kind = permission_kind(request);
            request.deny();
            if let Some(view_epoch) = live_document_epoch(&runtime, &retired) {
                emit_view_event(
                    &inner,
                    view_epoch,
                    DriverEvent::PermissionDenied {
                        tab_id: tab_id.clone(),
                        kind: kind.to_string(),
                    },
                );
            }
            true
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_run_file_chooser(move |_view, request| {
            // File uploads need a real user gesture bound to a system chooser;
            // this first version denies all chooser requests and explains it.
            request.cancel();
            if let Some(view_epoch) = live_document_epoch(&runtime, &retired) {
                emit_view_event(
                    &inner,
                    view_epoch,
                    DriverEvent::PermissionDenied {
                        tab_id: tab_id.clone(),
                        kind: "file-chooser".to_string(),
                    },
                );
            }
            true
        });
    }
}

pub(super) fn connect_authenticate(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let runtime = runtime.clone();
    let retired = retired.clone();
    web_view.connect_authenticate(move |_view, request| {
        if let Some(view_epoch) = live_document_epoch(&runtime, &retired) {
            let (owner, binding) = {
                let r = runtime.borrow();
                (r.window_label.clone(), r.document_guard.download_binding())
            };
            super::super::authentication::handle_authenticate(
                &inner,
                &tab_id,
                &owner,
                binding.as_ref(),
                view_epoch,
                request,
            )
        } else {
            request.cancel();
            true
        }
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
    retired: &Rc<Cell<bool>>,
    intentional: &Rc<std::cell::Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let runtime = runtime.clone();
    let retired = retired.clone();
    let intentional = intentional.clone();
    web_view.connect_web_process_terminated(move |_view, reason| {
        if intentional.get() || retired.get() {
            return;
        }
        let Some(view_epoch) = live_view_epoch(&runtime, &retired) else {
            return;
        };
        match reason {
            WebProcessTerminationReason::Crashed
            | WebProcessTerminationReason::ExceededMemoryLimit => {
                let mut state = runtime.borrow_mut();
                state.document_guard.invalidate_download();
                state.crashed = true;
                drop(state);
                emit_view_event(
                    &inner,
                    view_epoch,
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
    retired: &Rc<Cell<bool>>,
    intentional: &Rc<std::cell::Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let retired = retired.clone();
    let intentional = intentional.clone();
    web_view.connect_destroy(move |view| {
        // Mark retired before any registry mutation or synchronous signal.
        retired.set(true);
        if intentional.get() {
            return;
        }
        let removed = with_state(inner.id, |state| {
            state.take_view_if_same(&inner, &tab_id, view)
        });
        drop(removed);
    });
}
