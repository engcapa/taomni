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
    let main_ptr = view.main_resource().map(|main| main.as_ptr() as usize);
    let resource_ptr = resource.as_ptr() as usize;
    let is_main = main_ptr == Some(resource_ptr);
    let _ = (view_epoch, is_main);
    let mut state = runtime.borrow_mut();
    if state.resource_methods.len() >= 64 {
        state.resource_methods.clear();
    }
    state
        .resource_methods
        .insert(resource_ptr, (resource.clone(), method));
}
