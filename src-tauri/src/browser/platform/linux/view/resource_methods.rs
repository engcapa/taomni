//! Top-level WebResource request-method evidence for WebKitGTK.
//!
//! WebKitNavigationAction is frame-agnostic in this binding, so policy action
//! methods are never used as top-level identity. A trusted method is obtained
//! from the actual top-level WebResource object returned by
//! `WebView::main_resource()` and the URIRequest of `resource-load-started`.
//! When that evidence is unavailable the method remains Unknown (fail closed).

use super::super::PlatformInner;
use super::super::state::{ViewRuntime, live_epoch};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::glib::object::ObjectType;
use webkit2gtk::{URIRequest, URIRequestExt, WebResource, WebResourceExt, WebView, WebViewExt};

pub(super) use super::super::super::navigation::{
    normalize_http_method as normalized_request_method,
    resolve_top_level_method as resolve_started_method,
};

pub(super) fn handle_resource_load_started(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    view: &WebView,
    resource: &WebResource,
    request: &URIRequest,
) {
    let Some(view_epoch) = live_epoch(runtime, retired) else {
        return;
    };
    let Some(method) = request
        .http_method()
        .and_then(|value| normalized_request_method(value.as_str()))
    else {
        return;
    };
    let _ = (inner, tab_id);
    let resource_ptr = resource.as_ptr() as usize;
    if view
        .main_resource()
        .as_ref()
        .map(|main| main.as_ptr() as usize)
        != Some(resource_ptr)
    {
        return;
    }
    let mut state = runtime.borrow_mut();
    if !state.resource_capture_open
        || state.active_epoch != Some(view_epoch)
        || state
            .previous_main_resource
            .as_ref()
            .is_some_and(|previous| previous.as_ptr() == resource.as_ptr())
    {
        return;
    }
    // Only the exact current main resource, during the Started-to-Commit
    // interval. No late callback may create a synthetic navigation.
    state.resource_methods.clear();
    state
        .resource_methods
        .insert(resource_ptr, (resource.clone(), method));
}

/// Resolve only the exact main resource seen during this actual load. A
/// conflicting method is unknown; no prior resource is used as evidence.
pub(super) fn commit_method(runtime: &Rc<RefCell<ViewRuntime>>, view: &WebView) -> Option<String> {
    let mut state = runtime.borrow_mut();
    state.resource_capture_open = false;
    let resource = view.main_resource();
    let observed = resource
        .as_ref()
        .and_then(|resource| state.resource_methods.get(&(resource.as_ptr() as usize)))
        .map(|(_, method)| method.clone());
    let (method, _) = resolve_started_method(state.top_method.as_deref(), observed.as_deref());
    state.resource_methods.clear();
    state.previous_main_resource = resource;
    state.top_method = method.clone();
    state.top_method_known = method.is_some();
    method
}
