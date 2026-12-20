//! Navigation/response policy, load-event mapping, URI/title/history
//! observers and download interception for a native WebView.

use super::super::super::decide::{self, LoadFailureKind, NavigationVerdict};
use super::super::PlatformInner;
use super::super::state::{PendingNav, ViewRuntime, emit_event};
use crate::browser::driver::DriverEvent;
use crate::browser::policy;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::glib;
use webkit2gtk::*;

// ---------------------------------------------------------------------------
// Policy
// ---------------------------------------------------------------------------

pub(super) fn connect_policy(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
) {
    let handler_inner = inner.clone();
    let handler_tab = tab_id.to_string();
    let handler_runtime = runtime.clone();
    web_view.connect_decide_policy(move |view, decision, decision_type| {
        handle_decide_policy(
            &handler_inner,
            &handler_tab,
            &handler_runtime,
            view,
            decision,
            decision_type,
        )
    });
}

fn handle_decide_policy(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    view: &WebView,
    decision: &PolicyDecision,
    decision_type: PolicyDecisionType,
) -> bool {
    match decision_type {
        PolicyDecisionType::NavigationAction => {
            let Some(nav_decision) = decision.downcast_ref::<NavigationPolicyDecision>() else {
                return false;
            };
            let Some(mut action) = nav_decision.navigation_action() else {
                return false;
            };
            let Some(request) = action.request() else {
                return false;
            };
            let uri = request
                .uri()
                .map(|value| value.to_string())
                .unwrap_or_default();
            let is_redirect = action.is_redirect();
            match decide::classify_navigation_url(&uri) {
                NavigationVerdict::Allow => {
                    // Capture the navigation action for LoadStarted; WebKit's
                    // `uri()` is still the previous page at `STARTED` for link
                    // navigations and exposes no method/gesture on load events.
                    let method = request
                        .http_method()
                        .map(|value| value.to_ascii_uppercase());
                    let user_gesture = action.is_user_gesture();
                    runtime.borrow_mut().pending_nav = Some(PendingNav {
                        uri,
                        method,
                        user_gesture,
                        is_redirect,
                    });
                    false
                }
                NavigationVerdict::AllowBlank => false,
                NavigationVerdict::External { scheme } => {
                    decision.ignore();
                    if !is_redirect {
                        emit_event(
                            inner,
                            DriverEvent::ExternalProtocol {
                                tab_id: tab_id.to_string(),
                                scheme,
                            },
                        );
                    }
                    true
                }
                NavigationVerdict::Blocked { reason: _, kind } => {
                    decision.ignore();
                    // A blocked redirect surfaces through WebKit's own
                    // `load-failed` (policy change); only non-redirect blocks
                    // need an explicit notice.
                    if !is_redirect {
                        emit_event(
                            inner,
                            DriverEvent::PermissionDenied {
                                tab_id: tab_id.to_string(),
                                kind: kind.to_string(),
                            },
                        );
                    }
                    true
                }
            }
        }
        PolicyDecisionType::NewWindowAction => {
            // Let WebKit proceed to the `create` signal; `connect_create`
            // performs admission and returns no widget, which blocks the window.
            false
        }
        PolicyDecisionType::Response => {
            let Some(response_decision) = decision.downcast_ref::<ResponsePolicyDecision>() else {
                return false;
            };
            let Some(request) = response_decision.request() else {
                return false;
            };
            let uri = request
                .uri()
                .map(|value| value.to_string())
                .unwrap_or_default();
            let Ok(parsed) = url::Url::parse(&uri) else {
                return false;
            };
            if !matches!(parsed.scheme(), "http" | "https") || !policy::is_reserved_address(&parsed)
            {
                return false;
            }
            // Block responses from application-internal aliases, cloud metadata
            // and reserved local control ports even for subresources (fetch/XHR/
            // image) that never pass through navigation policy. With an explicit
            // proxy the forwarder already refuses the connection before it is
            // sent; this covers explicit direct mode as far as WebKit allows.
            decision.ignore();
            let current = view.uri().map(|value| value.to_string());
            if current.as_deref() == Some(uri.as_str()) {
                runtime.borrow_mut().failed_load = true;
                emit_event(
                    inner,
                    DriverEvent::LoadFailed {
                        tab_id: tab_id.to_string(),
                        url: uri,
                        is_main_frame: true,
                        error: decide::map_load_failure(
                            LoadFailureKind::Policy,
                            inner.route_is_proxy(),
                        ),
                    },
                );
            }
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Load events
// ---------------------------------------------------------------------------

pub(super) fn connect_load_handlers(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
) {
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        web_view.connect_load_changed(move |view, event| {
            handle_load_changed(&inner, &tab_id, &runtime, view, event);
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        web_view.connect_load_failed(move |view, _event, failing_uri, error| {
            handle_load_failed(&inner, &tab_id, &runtime, view, failing_uri, error)
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        web_view.connect_load_failed_with_tls_errors(
            move |view, failing_uri, _certificate, _flags| {
                handle_tls_failure(&inner, &tab_id, &runtime, view, failing_uri)
            },
        );
    }
}

/// Quarantine the actual native view immediately. Its runtime (not the tab
/// id) owns the token; Core's conditional destruction will never remove a
/// rebuilt view or a new navigation.
fn reject_document(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    view: &WebView,
    uri: &str,
) {
    let token = runtime.borrow_mut().document_guard.reject(uri);
    if let Some(token) = token {
        view.hide();
        emit_event(
            inner,
            DriverEvent::DocumentRejected {
                tab_id: tab_id.to_string(),
                token,
            },
        );
        view.stop_loading();
    }
}

fn handle_load_changed(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    view: &WebView,
    event: LoadEvent,
) {
    match event {
        LoadEvent::Started => {
            let (url, method, user_gesture, is_redirect) = {
                let mut state = runtime.borrow_mut();
                let pending = state.pending_nav.take();
                state.failed_load = false;
                state.tls_failure_pending = false;
                let fallback = view
                    .uri()
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                let url = pending
                    .as_ref()
                    .map(|nav| nav.uri.clone())
                    .unwrap_or(fallback);
                (
                    url,
                    pending.as_ref().and_then(|nav| nav.method.clone()),
                    pending
                        .as_ref()
                        .map(|nav| nav.user_gesture)
                        .unwrap_or(false),
                    pending.as_ref().map(|nav| nav.is_redirect).unwrap_or(false),
                )
            };
            if decide::validate_target_url(&url).is_ok() {
                runtime.borrow_mut().document_guard.begin_web();
                emit_event(
                    inner,
                    DriverEvent::LoadStarted {
                        tab_id: tab_id.to_string(),
                        url,
                        is_main_frame: true,
                        method,
                        user_gesture,
                        is_redirect,
                    },
                );
            }
            emit_observable_changes(inner, tab_id, runtime, view);
        }
        LoadEvent::Redirected => {
            let (url, method, user_gesture) = {
                let mut state = runtime.borrow_mut();
                let pending = state.pending_nav.take();
                let fallback = view
                    .uri()
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                (
                    pending
                        .as_ref()
                        .map(|nav| nav.uri.clone())
                        .unwrap_or(fallback),
                    pending.as_ref().and_then(|nav| nav.method.clone()),
                    pending
                        .as_ref()
                        .map(|nav| nav.user_gesture)
                        .unwrap_or(false),
                )
            };
            if decide::validate_target_url(&url).is_ok() {
                runtime.borrow_mut().document_guard.begin_web();
                emit_event(
                    inner,
                    DriverEvent::LoadStarted {
                        tab_id: tab_id.to_string(),
                        url,
                        is_main_frame: true,
                        method,
                        user_gesture,
                        is_redirect: true,
                    },
                );
            }
            emit_observable_changes(inner, tab_id, runtime, view);
        }
        LoadEvent::Committed => {
            let url = view
                .uri()
                .map(|value| value.to_string())
                .unwrap_or_default();
            if decide::validate_target_url(&url).is_ok() {
                runtime.borrow_mut().document_guard.accept_web_document();
                emit_event(
                    inner,
                    DriverEvent::LoadCommitted {
                        tab_id: tab_id.to_string(),
                        url,
                    },
                );
            } else {
                reject_document(inner, tab_id, runtime, view, &url);
            }
            emit_observable_changes(inner, tab_id, runtime, view);
        }
        LoadEvent::Finished => {
            let failed = {
                let mut state = runtime.borrow_mut();
                state.tls_failure_pending = false;
                std::mem::take(&mut state.failed_load)
            };
            if !failed {
                let url = view
                    .uri()
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                if decide::validate_target_url(&url).is_ok() {
                    runtime.borrow_mut().document_guard.accept_web_document();
                    emit_event(
                        inner,
                        DriverEvent::LoadFinished {
                            tab_id: tab_id.to_string(),
                            url,
                        },
                    );
                } else {
                    reject_document(inner, tab_id, runtime, view, &url);
                }
            }
            emit_observable_changes(inner, tab_id, runtime, view);
        }
        _ => {}
    }
}

fn handle_load_failed(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    view: &WebView,
    failing_uri: &str,
    error: &glib::Error,
) -> bool {
    let tls_already_reported = {
        let mut state = runtime.borrow_mut();
        let pending = state.tls_failure_pending;
        state.tls_failure_pending = false;
        state.failed_load = true;
        pending
    };
    if tls_already_reported {
        return false;
    }
    let kind = classify_load_failure(error);
    let mapped = decide::map_load_failure(kind, inner.route_is_proxy());
    let url = if decide::validate_target_url(failing_uri).is_ok() {
        failing_uri.to_string()
    } else {
        view.uri()
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    emit_event(
        inner,
        DriverEvent::LoadFailed {
            tab_id: tab_id.to_string(),
            url,
            is_main_frame: true,
            error: mapped,
        },
    );
    false
}

fn handle_tls_failure(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    _view: &WebView,
    failing_uri: &str,
) -> bool {
    {
        let mut state = runtime.borrow_mut();
        state.failed_load = true;
        state.tls_failure_pending = true;
    }
    let url = if decide::validate_target_url(failing_uri).is_ok() {
        failing_uri.to_string()
    } else {
        String::new()
    };
    // Never ignore a certificate/TLS error: no `allow_tls_certificate_for_host`
    // exception is ever registered, and no HTTP downgrade is attempted.
    emit_event(
        inner,
        DriverEvent::LoadFailed {
            tab_id: tab_id.to_string(),
            url,
            is_main_frame: true,
            error: decide::map_load_failure(LoadFailureKind::Tls, inner.route_is_proxy()),
        },
    );
    // Return false so the default handler also fails the load (the follow-up
    // `load-failed` is suppressed by `tls_failure_pending` above).
    false
}

fn classify_load_failure(error: &glib::Error) -> LoadFailureKind {
    if error.matches::<NetworkError>(NetworkError::Cancelled) {
        return LoadFailureKind::Cancelled;
    }
    if error.matches::<PolicyError>(PolicyError::FrameLoadInterruptedByPolicyChange) {
        return LoadFailureKind::Policy;
    }
    if error.domain() == PolicyError::quark() {
        return LoadFailureKind::Policy;
    }
    if error.matches::<NetworkError>(NetworkError::UnknownProtocol) {
        return LoadFailureKind::UnknownProtocol;
    }
    let message = error.message().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        return LoadFailureKind::Timeout;
    }
    if message.contains("proxy") {
        return LoadFailureKind::Proxy;
    }
    if message.contains("tls")
        || message.contains("certificate")
        || message.contains("ssl")
        || message.contains("handshake")
    {
        return LoadFailureKind::Tls;
    }
    LoadFailureKind::Network
}

// ---------------------------------------------------------------------------
// URI / title / history observability
// ---------------------------------------------------------------------------

pub(super) fn connect_observers(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
) {
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        web_view.connect_uri_notify(move |view| {
            emit_observable_changes(&inner, &tab_id, &runtime, view);
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        web_view.connect_title_notify(move |view| {
            emit_observable_changes(&inner, &tab_id, &runtime, view);
        });
    }
}

/// Compare the view's top-level URI, title and back/forward availability with
/// the cached runtime and emit only changed values. URI changes are filtered to
/// validated HTTP(S) non-reserved targets so blocked/redirected-internal URLs
/// never become the address shown by the trusted chrome.
fn emit_observable_changes(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    view: &WebView,
) {
    let raw_uri = view
        .uri()
        .map(|value| value.to_string())
        .unwrap_or_default();
    let valid = decide::validate_target_url(&raw_uri).is_ok();
    if !view.is_loading() && !valid && !runtime.borrow().document_guard.initial_blank_allowed() {
        reject_document(inner, tab_id, runtime, view, &raw_uri);
    }
    if runtime.borrow().document_guard.quarantined() {
        return;
    }
    let uri = valid.then_some(raw_uri);
    let title = view
        .title()
        .map(|value| value.to_string())
        .unwrap_or_default();
    let can_back = view.can_go_back();
    let can_forward = view.can_go_forward();
    let mut events = Vec::new();
    {
        let mut state = runtime.borrow_mut();
        if let Some(uri) = uri {
            if uri != state.uri {
                state.uri = uri.clone();
                events.push(DriverEvent::UriChanged {
                    tab_id: tab_id.to_string(),
                    url: uri,
                    is_main_frame: true,
                });
            }
        }
        let clean_title = crate::browser::model::sanitize_title(&title);
        if !clean_title.is_empty() && clean_title != state.title {
            state.title = clean_title.clone();
            events.push(DriverEvent::TitleChanged {
                tab_id: tab_id.to_string(),
                title: clean_title,
            });
        }
        if can_back != state.can_go_back || can_forward != state.can_go_forward {
            state.can_go_back = can_back;
            state.can_go_forward = can_forward;
            events.push(DriverEvent::HistoryChanged {
                tab_id: tab_id.to_string(),
                can_go_back: can_back,
                can_go_forward: can_forward,
            });
        }
    }
    for event in events {
        emit_event(inner, event);
    }
}
