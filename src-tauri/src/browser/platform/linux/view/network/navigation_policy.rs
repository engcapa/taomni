//! Frame-agnostic policy and exact Core/history provenance.
use super::*;

pub(super) fn navigation_policy(
    runtime: &Rc<RefCell<ViewRuntime>>,
    view_epoch: u64,
    action: &mut NavigationAction,
    request: &URIRequest,
    uri: &str,
) -> (NavigationVerdict, Option<glib::GString>, bool) {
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
    let (verdict, original) = {
        let mut state = runtime.borrow_mut();
        // Only a previously committed pair from this view and the
        // immediately selected Core destination can supply history
        // provenance. DevelopmentOrigin still requires the current
        // committed origin and an exact scheme, host and port match.
        let selected = state.history.take_source(view_epoch, uri, history_get);
        if super::super::super::super::navigation::is_frame_srcdoc_uri(uri) {
            return (NavigationVerdict::AllowBlank, site, false);
        }
        // No frame-level initiator is exposed here. Only the exact
        // Core-issued document may open a local target for the first time.
        let explicit = !is_redirect
            && method.as_deref() == Some("GET")
            && (state.pending_nav.as_ref().is_some_and(|p| p.uri == uri)
                || state.top_start_url.as_deref() == Some(uri));
        let source =
            taomni_browser_routing::address_space::native_same_origin(site.as_deref(), uri);
        let live = &state.document_guard.development_origin;
        let history = selected.and_then(|from| live.selected_history(&from, uri));
        let original = explicit || history.is_some();
        let verdict = decide::scoped_navigation(
            uri,
            Some(history.as_ref().unwrap_or(live)),
            source,
            original,
        );
        (verdict, original)
    };
    (verdict, site, original)
}
