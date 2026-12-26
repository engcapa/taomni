//! Navigation/response policy, load-event mapping, URI/title/history
//! observers and download interception for a native WebView.
//!
//! Lifecycle limitation: WebKitGTK 2.52 exposes no per-navigation identifier.
//! Retired/rebuilt/quarantined views are blocked by the shared retired marker
//! and Core view epoch, and Core advances that epoch on explicit navigation,
//! rejection and rebuild. A late callback from an earlier navigation inside
//! the same still-live view cannot be matched natively; that residual gap is
//! recorded for native CI rather than claimed as complete isolation.

use super::super::super::decide::{self, LoadFailureKind, NavigationVerdict};
use super::super::super::navigation::is_invalid_top_level_document;
use super::super::PlatformInner;
use super::super::state::{
    PendingNav, ViewRuntime, emit_view_event, live_document_epoch, live_epoch,
};
use crate::browser::driver::DriverEvent;
use crate::browser::policy;
mod error_class;
mod failure_signals;
use error_class::classify_load_failure;
use failure_signals::{handle_load_failed, handle_tls_failure};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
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
    retired: &Rc<Cell<bool>>,
    qa_link: Option<Rc<super::fixture_link_trace::Tracker>>,
) {
    let handler_inner = inner.clone();
    let handler_tab = tab_id.to_string();
    let handler_runtime = runtime.clone();
    let handler_retired = retired.clone();
    web_view.connect_decide_policy(move |view, decision, decision_type| {
        handle_decide_policy(
            &handler_inner,
            &handler_tab,
            &handler_runtime,
            &handler_retired,
            view,
            decision,
            decision_type,
            qa_link.as_deref(),
        )
    });
}

fn handle_decide_policy(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    view: &WebView,
    decision: &PolicyDecision,
    decision_type: PolicyDecisionType,
    qa_link: Option<&super::fixture_link_trace::Tracker>,
) -> bool {
    if retired.get() || inner.admit_sandbox().is_err() {
        if matches!(
            decision_type,
            PolicyDecisionType::NavigationAction | PolicyDecisionType::Response
        ) {
            decision.ignore();
            return true;
        }
        return false;
    }
    if runtime.borrow().document_guard.quarantined() {
        if matches!(
            decision_type,
            PolicyDecisionType::NavigationAction | PolicyDecisionType::Response
        ) {
            decision.ignore();
            return true;
        }
        return false;
    }
    let Some(view_epoch) = live_epoch(runtime, retired) else {
        if matches!(
            decision_type,
            PolicyDecisionType::NavigationAction | PolicyDecisionType::Response
        ) {
            decision.ignore();
            return true;
        }
        return false;
    };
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
            // WebKitGTK exposes no reliable main-frame flag on
            // WebKitNavigationAction: a frame-agnostic policy callback must
            // never be cancelled merely because its URL differs from the
            // top-level pending target, and it must never overwrite top-level
            // pending/active state. Only load-changed/observable callbacks,
            // which are top-level, own top-level attribution.
            let method = request.http_method();
            let site = request
                .http_headers()
                .and_then(|headers| headers.one("Sec-Fetch-Site"));
            let history_get = action.navigation_type() == NavigationType::BackForward
                && !is_redirect
                && method.as_deref() == Some("GET")
                && matches!(site.as_deref(), None | Some("none" | "same-origin"));
            let verdict = {
                let mut state = runtime.borrow_mut();
                // Only a previously committed pair from this view and the
                // immediately selected Core destination can supply history
                // provenance. DevelopmentOrigin still requires the current
                // committed origin and an exact scheme, host and port match.
                let selected = state.history.take_source(view_epoch, &uri, history_get);
                if super::super::super::navigation::is_frame_srcdoc_uri(&uri) {
                    return false;
                }
                // No frame-level initiator is exposed here. Only the exact
                // Core-issued document may open a local target for the first time.
                let explicit = !is_redirect
                    && method.as_deref() == Some("GET")
                    && (state.pending_nav.as_ref().is_some_and(|p| p.uri == uri)
                        || state.top_start_url.as_deref() == Some(&uri));
                let source = taomni_browser_routing::address_space::native_same_origin(
                    site.as_deref(),
                    &uri,
                );
                let live = &state.document_guard.development_origin;
                let history = selected.and_then(|from| live.selected_history(&from, &uri));
                decide::scoped_navigation(
                    &uri,
                    Some(history.as_ref().unwrap_or(live)),
                    source,
                    explicit || history.is_some(),
                )
            };
            // Describe this already-computed verdict only. Never use a
            // pointer/URI observation as authority to admit local traffic.
            if let Some(trace) = qa_link
                && super::super::state::live_document_epoch(runtime, retired).is_some()
            {
                use super::fixture_link_trace::{Disposition, log};
                let disposition = match &verdict {
                    NavigationVerdict::Allow | NavigationVerdict::AllowBlank => {
                        Disposition::Allowed
                    }
                    NavigationVerdict::Blocked {
                        kind: "local-address-scope",
                        ..
                    } => Disposition::ScopeDenied,
                    _ => Disposition::Other,
                };
                log(trace.policy(
                    view.uri().as_deref(),
                    &uri,
                    action.navigation_type() == NavigationType::LinkClicked,
                    action.is_user_gesture(),
                    site.as_deref(),
                    disposition,
                ));
            }
            match verdict {
                NavigationVerdict::Allow => {
                    // Policy is frame-agnostic: leave top-level active_epoch
                    // and pending_nav untouched; top-level load-changed
                    // Started sets active_epoch and consumes Core's pending.
                    false
                }
                NavigationVerdict::AllowBlank => false,
                NavigationVerdict::External { scheme } => {
                    decision.ignore();
                    if !is_redirect {
                        emit_view_event(
                            inner,
                            view_epoch,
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
                        emit_view_event(
                            inner,
                            view_epoch,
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
                let Some(epoch) = live_document_epoch(runtime, retired) else {
                    return true;
                };
                runtime.borrow_mut().failed_load = true;
                emit_view_event(
                    inner,
                    epoch,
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
    retired: &Rc<Cell<bool>>,
) {
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_load_changed(move |view, event| {
            handle_load_changed(&inner, &tab_id, &runtime, &retired, view, event);
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_load_failed(move |view, event, failing_uri, error| {
            handle_load_failed(
                &inner,
                &tab_id,
                &runtime,
                &retired,
                view,
                event,
                failing_uri,
                error,
            )
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_load_failed_with_tls_errors(
            move |view, failing_uri, certificate, flags| {
                handle_tls_failure(
                    &inner,
                    &tab_id,
                    &runtime,
                    &retired,
                    view,
                    failing_uri,
                    certificate,
                    flags,
                )
            },
        );
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_resource_load_started(move |view, resource, request| {
            super::resource_methods::handle_resource_load_started(
                &inner, &tab_id, &runtime, &retired, view, resource, request,
            );
        });
    }
}

/// Quarantine the actual native view immediately. Its runtime (not the tab
/// id) owns the token; Core's conditional destruction will never remove a
/// rebuilt view or a new navigation.
fn reject_document(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    view: &WebView,
    uri: &str,
) {
    if retired.get() {
        return;
    }
    let rejected = {
        let mut state = runtime.borrow_mut();
        match state.document_guard.reject(uri) {
            Some(token) => Some((token, state.view_epoch)),
            None => None,
        }
    };
    if let Some((token, view_epoch)) = rejected {
        view.hide();
        emit_view_event(
            inner,
            view_epoch,
            DriverEvent::DocumentRejected {
                tab_id: tab_id.to_string(),
                token,
            },
        );
        view.stop_loading();
    }
}

fn explicit_get(pending: Option<&PendingNav>) -> Option<&str> {
    let pending = pending?;
    (pending.method.as_deref() == Some("GET") && decide::validate_target_url(&pending.uri).is_ok())
        .then_some(pending.uri.as_str())
}

fn awaiting_explicit_start(state: &ViewRuntime) -> bool {
    state.active_epoch != Some(state.view_epoch)
        && explicit_get(state.pending_nav.as_ref()).is_some()
}

fn handle_load_changed(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    view: &WebView,
    event: LoadEvent,
) {
    let Some(view_epoch) = live_epoch(runtime, retired) else {
        return;
    };
    match event {
        LoadEvent::Started => {
            runtime.borrow_mut().history.clear_selection();
            runtime.borrow_mut().active_epoch = Some(view_epoch);
            // STARTED may expose either the previous or the new resource.
            // Retain only the prior load's recorded resource as negative
            // evidence; do not sample a potentially new resource as the old one.
            let (url, method, method_known, user_gesture, is_redirect, method_conflict) = {
                let mut state = runtime.borrow_mut();
                if let Some(previous) = state
                    .resource_methods
                    .values()
                    .next()
                    .map(|(resource, _)| resource.clone())
                {
                    state.previous_main_resource = Some(previous);
                }
                state.resource_methods.clear();
                state.resource_capture_open = true;
                let pending = state.pending_nav.take();
                state
                    .main_document
                    .started(view_epoch, explicit_get(pending.as_ref()));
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
                let pending_method = pending.as_ref().and_then(|nav| nav.method.as_deref());
                let (method, method_known) =
                    super::resource_methods::resolve_started_method(pending_method, None);
                let method_conflict = pending.is_none();
                let gesture = pending
                    .as_ref()
                    .map(|nav| nav.user_gesture)
                    .unwrap_or(false);
                let redirect = pending.as_ref().map(|nav| nav.is_redirect).unwrap_or(false);
                state.top_method = method.clone();
                state.top_method_known = method_known;
                state.top_start_url = Some(url.clone());
                state.top_start_gesture = gesture;
                state.top_start_redirect = redirect;
                (
                    url,
                    method,
                    method_known,
                    gesture,
                    redirect,
                    method_conflict,
                )
            };
            if decide::validate_target_url(&url).is_ok() {
                let Some(epoch) = live_document_epoch(runtime, retired) else {
                    return;
                };
                runtime.borrow_mut().document_guard.begin_web();
                emit_view_event(
                    inner,
                    epoch,
                    DriverEvent::LoadStarted {
                        tab_id: tab_id.to_string(),
                        url,
                        is_main_frame: true,
                        method: if method_known {
                            method
                        } else if method_conflict {
                            Some("UNKNOWN".to_string())
                        } else {
                            None
                        },
                        user_gesture,
                        is_redirect,
                    },
                );
            }
            emit_observable_changes(inner, tab_id, runtime, retired, view);
        }
        LoadEvent::Redirected => {
            if live_document_epoch(runtime, retired).is_none() {
                return;
            }
            let main_uri = view
                .main_resource()
                .and_then(|main| main.uri())
                .map(|value| value.to_string())
                .filter(|value| !value.trim().is_empty());
            let (url, method, method_known, user_gesture) = {
                let mut state = runtime.borrow_mut();
                state.main_document.redirected();
                let pending = state.pending_nav.take();
                let fallback = view
                    .uri()
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                let pending_method = pending
                    .as_ref()
                    .and_then(|nav| nav.method.as_deref())
                    .and_then(super::resource_methods::normalized_request_method);
                let (method, method_known) = match pending_method {
                    Some(method) => (Some(method), true),
                    None => (state.top_method.clone(), state.top_method_known),
                };
                let url = pending
                    .as_ref()
                    .map(|nav| nav.uri.clone())
                    .or(main_uri)
                    .unwrap_or(fallback);
                let gesture = pending
                    .as_ref()
                    .map(|nav| nav.user_gesture)
                    .unwrap_or(state.top_start_gesture);
                state.top_method = method.clone();
                state.top_method_known = method_known;
                state.top_start_url = Some(url.clone());
                state.top_start_gesture = gesture;
                state.top_start_redirect = true;
                (url, method, method_known, gesture)
            };
            if decide::validate_target_url(&url).is_ok() {
                let Some(epoch) = live_document_epoch(runtime, retired) else {
                    return;
                };
                runtime.borrow_mut().document_guard.begin_web();
                emit_view_event(
                    inner,
                    epoch,
                    DriverEvent::LoadStarted {
                        tab_id: tab_id.to_string(),
                        url,
                        is_main_frame: true,
                        method: if method_known { method } else { None },
                        user_gesture,
                        is_redirect: true,
                    },
                );
            }
            emit_observable_changes(inner, tab_id, runtime, retired, view);
        }
        LoadEvent::Committed => {
            if live_epoch(runtime, retired).is_none() {
                return;
            }
            let url = view
                .uri()
                .map(|value| value.to_string())
                .unwrap_or_default();
            let initial_blank_allowed = {
                let mut state = runtime.borrow_mut();
                state.main_document.committed();
                state.document_guard.initial_blank_allowed()
            };
            if is_invalid_top_level_document(&url, initial_blank_allowed) {
                // Actual current live top-level document is invalid: reject
                // independently of admitted-document identity gates.
                reject_document(inner, tab_id, runtime, retired, view, &url);
                return;
            }
            if decide::validate_target_url(&url).is_err() {
                return;
            }
            let Some(epoch) = live_document_epoch(runtime, retired) else {
                return;
            };
            if inner.route_is_proxy() {
                let status = view
                    .main_resource()
                    .and_then(|r| r.response())
                    .map(|r| r.status_code());
                let failure = failure_signals::proxy_commit_failure(
                    &mut runtime.borrow_mut(),
                    epoch,
                    tab_id,
                    &url,
                    status,
                );
                if let Some(event) = failure {
                    view.hide();
                    emit_view_event(inner, epoch, event);
                    view.stop_loading();
                    return;
                }
            }
            let item = view
                .back_forward_list()
                .and_then(|list| list.current_item());
            let item = item.filter(|i| i.uri().as_deref() == Some(url.as_str()));
            if live_document_epoch(runtime, retired) != Some(epoch) {
                return;
            }
            let method = super::resource_methods::commit_method(runtime, view);
            if let Some(item) = item {
                runtime
                    .borrow_mut()
                    .history
                    .commit(item, &url, method.as_deref());
            }
            runtime
                .borrow_mut()
                .document_guard
                .development_origin
                .committed(&url);
            runtime.borrow_mut().document_guard.accept_web_document();
            emit_view_event(
                inner,
                epoch,
                DriverEvent::LoadCommittedWithMethod {
                    tab_id: tab_id.to_string(),
                    url,
                    method,
                },
            );
            emit_observable_changes(inner, tab_id, runtime, retired, view);
        }
        LoadEvent::Finished => {
            if live_epoch(runtime, retired).is_none() {
                return;
            }
            let raw_uri = view.uri().map(|uri| uri.to_string()).unwrap_or_default();
            let (failed, absent) = {
                let mut state = runtime.borrow_mut();
                let absent = state.main_document.absent_at_finish(view_epoch, &raw_uri);
                state.main_document.finished();
                state.tls_failure_pending = false;
                (std::mem::take(&mut state.failed_load), absent)
            };
            if !failed && !absent {
                let url = raw_uri;
                let initial_blank_allowed = runtime.borrow().document_guard.initial_blank_allowed();
                if is_invalid_top_level_document(&url, initial_blank_allowed) {
                    reject_document(inner, tab_id, runtime, retired, view, &url);
                    return;
                }
                if decide::validate_target_url(&url).is_err() {
                    return;
                }
                let Some(epoch) = live_document_epoch(runtime, retired) else {
                    return;
                };
                runtime
                    .borrow_mut()
                    .document_guard
                    .development_origin
                    .committed(&url);
                runtime.borrow_mut().document_guard.accept_web_document();
                emit_view_event(
                    inner,
                    epoch,
                    DriverEvent::LoadFinished {
                        tab_id: tab_id.to_string(),
                        url,
                    },
                );
            }
            {
                let mut state = runtime.borrow_mut();
                state.resource_methods.clear();
                state.resource_capture_open = false;
                state.previous_main_resource = view.main_resource();
                state.top_method = None;
                state.top_method_known = false;
                state.top_start_url = None;
                state.top_start_redirect = false;
            }
            if !absent {
                emit_observable_changes(inner, tab_id, runtime, retired, view);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// URI / title / history observability
// ---------------------------------------------------------------------------

pub(super) fn connect_observers(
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
        web_view.connect_uri_notify(move |view| {
            emit_observable_changes(&inner, &tab_id, &runtime, &retired, view);
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        web_view.connect_title_notify(move |view| {
            emit_observable_changes(&inner, &tab_id, &runtime, &retired, view);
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
    retired: &Rc<Cell<bool>>,
    view: &WebView,
) {
    let Some(view_epoch) = live_epoch(runtime, retired) else {
        return;
    };
    let raw_uri = view
        .uri()
        .map(|value| value.to_string())
        .unwrap_or_default();
    let valid = decide::validate_target_url(&raw_uri).is_ok();
    let initial_blank_allowed = {
        let state = runtime.borrow();
        if state.main_document.absent_observation(
            view_epoch,
            &raw_uri,
            awaiting_explicit_start(&state),
        ) {
            // No address, title, history, or authority is published while the
            // physical view has no committed document.
            return;
        }
        state.document_guard.initial_blank_allowed()
    };
    if !view.is_loading() && is_invalid_top_level_document(&raw_uri, initial_blank_allowed) {
        reject_document(inner, tab_id, runtime, retired, view, &raw_uri);
        return;
    }
    let Some(view_epoch) = live_document_epoch(runtime, retired) else {
        return;
    };
    let quarantined = runtime.borrow().document_guard.quarantined();
    if quarantined {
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
        emit_view_event(inner, view_epoch, event);
    }
}
