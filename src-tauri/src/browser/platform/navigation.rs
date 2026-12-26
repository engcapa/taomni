//! Pure view/navigation identity lifetime rules shared by native adapters.
//!
//! A view generation (`view_epoch`) and an admitted navigation identity are
//! separate: reusing an idempotent request keeps both, while a superseding
//! request retires the old admitted identity before native calls. Retired
//! native ids are remembered so late callbacks cannot be rebound to a newer
//! request. Non-wasm callbacks without a native navigation id
//! (SourceChanged/KVO) must pass an explicit document gate, and unknown ids
//! are never accepted as commits.

mod gate;
pub(crate) use gate::{ActiveNavigation, NavigationGate, SourceDecision};

mod ids;
pub(crate) use ids::{
    MAX_TRACKED_NAVIGATIONS, NavigationIdTable, NavigationRegistration, NavigationRegistrationKind,
    PolicyIntent, PolicyIntentTable, ResponseExpectation, ResponseExpectationTable, ViewOrigin,
};

impl NavigationGate {
    /// NavigationCompleted.Source / WKWebView.URL can still name the previous
    /// document on failure. Use this original admitted navigation before its
    /// identity is retired; conflicting native failure URLs are not retried.
    pub(crate) fn failing_target(
        &self,
        epoch: u64,
        id: Option<u64>,
        reported: Option<&str>,
    ) -> Option<String> {
        let id = id?;
        let nav = self
            .active()
            .filter(|x| x.id == Some(id) && x.epoch == epoch && epoch == self.epoch())?;
        let target = super::decide::validate_target_url(nav.uri.as_deref()?).ok()?;
        if let Some(actual) = reported {
            if super::decide::validate_target_url(actual).ok().as_deref() != Some(target.as_str()) {
                return None;
            }
        }
        Some(target)
    }
}

/// `about:srcdoc` is a legal frame-local document URI. The frame-agnostic
/// Linux policy may allow it; if it ever appears as an actual top-level
/// document the top-level invalid-document check quarantines it.
pub(crate) fn is_frame_srcdoc_uri(raw: &str) -> bool {
    raw.trim().eq_ignore_ascii_case("about:srcdoc")
}

/// Security check for the actual current live top-level document, independent
/// of business-event identity/pending gates. Only a real initial blank
/// (empty/about:blank before any web navigation) is exempt; subframes are
/// handled by their own callbacks and never reach this top-level check.
pub(crate) fn is_invalid_top_level_document(raw: &str, initial_blank_allowed: bool) -> bool {
    use super::decide::{NavigationVerdict, classify_navigation_url, validate_target_url};
    if validate_target_url(raw).is_ok() {
        return false;
    }
    if initial_blank_allowed
        && (raw.trim().is_empty() || classify_navigation_url(raw) == NavigationVerdict::AllowBlank)
    {
        return false;
    }
    true
}

/// Re-check after positioning/window-bounds native calls and before
/// `SetIsVisible(true)`: a synchronous rejection or view replacement during
/// positioning must prevent the quarantined/retired view from being shown.
pub(crate) fn allow_reveal(container_matches: bool, live: bool) -> bool {
    container_matches && live
}

#[cfg(test)]
mod tests;

/// Normalize an engine-observed HTTP method; empty/UNKNOWN stays absent so it
/// can never be treated as a confirmed GET.
pub(crate) fn normalize_http_method(raw: &str) -> Option<String> {
    let method = raw.trim().to_ascii_uppercase();
    (!method.is_empty() && method != "UNKNOWN").then_some(method)
}

/// Decide the top-level Started method from trusted Core-pending evidence or
/// the exact top-level WebResource request evidence. Frame action methods are
/// never passed here; missing evidence remains Unknown.
pub(crate) fn top_level_method_conflict(
    pending_method: Option<&str>,
    resource_method: Option<&str>,
) -> bool {
    match (
        pending_method.and_then(normalize_http_method),
        resource_method.and_then(normalize_http_method),
    ) {
        (Some(pending), Some(resource)) => pending != resource,
        _ => false,
    }
}

pub(crate) fn resolve_top_level_method(
    pending_method: Option<&str>,
    resource_method: Option<&str>,
) -> (Option<String>, bool) {
    let pending = pending_method.and_then(normalize_http_method);
    let resource = resource_method.and_then(normalize_http_method);
    match (pending, resource) {
        (Some(pending), Some(resource)) if pending == resource => (Some(pending), true),
        // Conflicting trusted evidence is Unknown, never a replayable GET.
        (Some(_), Some(_)) => (None, false),
        (Some(pending), None) => (Some(pending), true),
        (None, Some(resource)) => (Some(resource), true),
        (None, None) => (None, false),
    }
}

/// A policy rejection must not cancel/retire a provisional successor when the
/// frame-agnostic action could belong to an older same-URL navigation. Its own
/// native terminal (or explicit user action) decides; no direct terminal is
/// fabricated for a successor that may not be the rejected request.
pub(crate) fn policy_rejection_preserves_provisional(active_provisional: bool) -> bool {
    active_provisional
}

/// Download attribution is required only for non-displayable responses (and
/// never for an ordinary displayable main-frame response or a redirect hop).
pub(crate) fn response_requires_download_attribution(
    is_main: bool,
    is_redirect: bool,
    can_show_mime: bool,
) -> bool {
    if !is_main {
        return !can_show_mime;
    }
    !is_redirect && !can_show_mime
}

#[cfg(test)]
mod failure_target_tests {
    use super::*;
    #[test]
    fn original_navigation_not_the_visible_page_identifies_a_failure() {
        let mut g = NavigationGate::new(3);
        assert!(g.admit_start(3, 7, Some("https://one.example/".into())));
        assert!(g.admit_redirect(3, 7, Some("https://two.example/next".into())));
        assert_eq!(
            g.failing_target(3, Some(7), None).as_deref(),
            Some("https://two.example/next")
        );
        assert!(
            g.failing_target(3, Some(7), Some("https://one.example/"))
                .is_none()
        );
        assert!(g.failing_target(3, None, None).is_none());
        assert!(g.failing_target(3, Some(8), None).is_none());
        g.supersede(4);
        assert!(g.failing_target(3, Some(7), None).is_none());
    }
}
