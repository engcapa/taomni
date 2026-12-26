//! macOS native-load issuance bound to Core view epochs and returned
//! WKNavigation identities.

use super::super::navigation::ActiveNavigation;
use super::PlatformInner;
use super::delegates::{fail_event_with_id, quarantine_unadmitted, webview_url};
use super::state::{self, StartEmission};
use crate::browser::driver::DriverEvent;
use crate::browser::model::BrowserError;
use objc2::Message;
use objc2::rc::Retained;
use objc2_foundation::{NSError, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{WKNavigation, WKWebView};
use std::sync::Arc;

fn load_url(
    webview: &WKWebView,
    url: &str,
) -> Result<Option<Retained<WKNavigation>>, BrowserError> {
    let text = NSString::from_str(url);
    let ns_url = NSURL::URLWithString(&text).ok_or_else(|| BrowserError::unavailable("url"))?;
    let request = NSURLRequest::requestWithURL(&ns_url);
    Ok(unsafe { webview.loadRequest(&request) })
}

fn emit_start(inner: &Arc<PlatformInner>, tab: &str, start: &StartEmission) {
    inner.emit_view(
        start.epoch,
        DriverEvent::LoadStarted {
            tab_id: tab.to_string(),
            url: start.url.clone(),
            is_main_frame: true,
            method: start.method.clone(),
            user_gesture: start.user_gesture,
            is_redirect: false,
        },
    );
}

pub(super) fn bind_issued_result(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    returned: Option<Retained<WKNavigation>>,
    previous: Option<ActiveNavigation>,
    uri_key: Option<String>,
) -> Result<Option<StartEmission>, BrowserError> {
    type BindOutcome =
        Result<Option<(Option<StartEmission>, Option<(u64, Retained<NSError>)>)>, BrowserError>;
    let issued = returned.is_some();
    let outcome = state::with_view(inner.id, tab, move |entry| -> BindOutcome {
        if !std::ptr::eq(&*entry.webview, webview) {
            return Err(BrowserError::unavailable("view"));
        }
        if entry.runtime.crashed || entry.runtime.document_guard.quarantined() {
            entry.runtime.issuing = false;
            entry.runtime.deferred_starts.clear();
            entry.runtime.deferred_failures.clear();
            return Err(BrowserError::unavailable("view-quarantined"));
        }
        entry.runtime.issuing = false;
        let deferred_starts = std::mem::take(&mut entry.runtime.deferred_starts);
        let deferred_failures = std::mem::take(&mut entry.runtime.deferred_failures);
        let epoch = entry.runtime.view_epoch;
        match returned {
            Some(navigation) => {
                let Some(id) = entry.register_navigation(&navigation) else {
                    entry.runtime.navigation.abort_issue(epoch);
                    return Err(BrowserError::unavailable("view-identity-saturated"));
                };
                if !entry.runtime.navigation.finish_issue(epoch, id, uri_key) {
                    entry.runtime.active_navigation = None;
                    return Err(BrowserError::unavailable("navigation-bind"));
                }
                entry.runtime.active_navigation = Some(navigation.retain());
                entry.ensure_response_expectation(id);
                for (old_id, _) in deferred_failures
                    .iter()
                    .filter(|(candidate, _)| *candidate != id)
                {
                    entry.runtime.navigation_ids.retire(*old_id);
                    entry.runtime.navigation.retire_known(*old_id);
                    entry
                        .runtime
                        .response_expectations
                        .finish_navigation(*old_id);
                }
                if let Some((failure_id, error)) = deferred_failures
                    .into_iter()
                    .find(|(candidate, _)| *candidate == id)
                {
                    return Ok(Some((None, Some((failure_id, error)))));
                }
                let start = deferred_starts
                    .into_iter()
                    .rev()
                    .find(|(candidate, _)| *candidate == id)
                    .and_then(|(_, fallback)| {
                        entry.admit_started_navigation(&navigation, &fallback)
                    });
                Ok(Some((start, None)))
            }
            None => {
                if let Some(previous) = previous {
                    entry.restore_navigation_issue(epoch, previous);
                } else {
                    entry.runtime.navigation.abort_issue(epoch);
                }
                Ok(None)
            }
        }
    });
    let outcome = match outcome.ok_or_else(|| BrowserError::unavailable("view"))? {
        Ok(outcome) => outcome,
        Err(error) => {
            // A real returned native load could not be admitted. Never leave
            // that document visible; the helper also checks physical view identity.
            if issued {
                quarantine_unadmitted(inner, tab, webview);
            }
            return Err(error);
        }
    };
    let Some((start, failure)) = outcome else {
        return Ok(None);
    };
    if let Some((failure_id, error)) = failure {
        fail_event_with_id(inner, tab, webview, failure_id, &*error);
        return Ok(None);
    }
    if let Some(start) = start {
        emit_start(inner, tab, &start);
        Ok(Some(start))
    } else {
        Ok(None)
    }
}

pub(super) fn load_and_bind(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    url: &str,
) -> Result<(), BrowserError> {
    super::environment::verify_navigation_binding(inner, webview, url)?;
    let previous = state::with_view(
        inner.id,
        tab,
        |entry| -> Result<Option<ActiveNavigation>, BrowserError> {
            if !std::ptr::eq(&*entry.webview, webview)
                || entry.runtime.crashed
                || entry.runtime.document_guard.quarantined()
            {
                return Err(BrowserError::unavailable("view"));
            }
            let epoch = entry.runtime.view_epoch;
            entry
                .begin_navigation_issue(epoch)
                .map_err(|_| BrowserError::unavailable("view-identity-saturated"))
        },
    );
    let previous = previous.ok_or_else(|| BrowserError::unavailable("view"))??;
    let returned = load_url(webview, url);
    match returned {
        Ok(returned) => {
            let uri_key = Some(state::navigation_uri_key(url));
            let missing = returned.is_none();
            bind_issued_result(inner, tab, webview, returned, previous, uri_key)?;
            if missing {
                return Err(BrowserError::unavailable("navigation-not-started"));
            }
            Ok(())
        }
        Err(error) => {
            let _ = state::with_view(inner.id, tab, move |entry| {
                if !std::ptr::eq(&*entry.webview, webview) {
                    return;
                }
                entry.runtime.issuing = false;
                entry.runtime.deferred_starts.clear();
                entry.runtime.deferred_failures.clear();
                if let Some(previous) = previous {
                    let epoch = entry.runtime.view_epoch;
                    entry.restore_navigation_issue(epoch, previous);
                } else {
                    entry
                        .runtime
                        .navigation
                        .abort_issue(entry.runtime.view_epoch);
                }
            });
            Err(error)
        }
    }
}

/// Submit the exact native history item, not the currently displayed (often
/// still previous) URL. Local-origin admission remains a one-shot proof tied
/// to this view and a GET previously committed at both list items.
pub(super) fn navigation_action_main(
    inner: &Arc<PlatformInner>,
    tab: &str,
    action: &'static str,
) -> Result<(), BrowserError> {
    use super::history::MoveTarget;
    use crate::browser::model::ErrorCode;
    let setup = state::with_view(inner.id, tab, |entry| {
        super::environment::verify_view_binding(inner, &entry.webview)?;
        if entry.runtime.crashed {
            return Err(BrowserError::new(ErrorCode::EngineCrashed, true).detail("crashed"));
        }
        if entry.runtime.document_guard.quarantined() {
            return Err(BrowserError::new(ErrorCode::Unavailable, true).detail("view-quarantined"));
        }
        if !entry.can_issue_navigation() {
            return Err(
                BrowserError::new(ErrorCode::Unavailable, true).detail("view-identity-saturated")
            );
        }
        let target = match action {
            "back" | "forward" => Some(
                MoveTarget::from_webview(&entry.webview, action == "back")
                    .ok_or_else(|| BrowserError::unavailable("history-target-unavailable"))?,
            ),
            "reload" => None,
            _ => return Err(BrowserError::unavailable("navigation-action")),
        };
        let current = webview_url(&entry.webview);
        let uri = target
            .as_ref()
            .map_or(current.as_str(), |target| target.url.as_str());
        super::environment::verify_navigation_binding(inner, &entry.webview, uri)?;
        let epoch = entry.runtime.view_epoch;
        let eligible = !entry.runtime.failed_load
            && entry.runtime.pending_nav.is_none()
            && !entry.runtime.issuing
            && entry.runtime.uri == current
            && entry
                .runtime
                .navigation
                .committed_document_identity(epoch)
                .is_some();
        entry.runtime.document_guard.prepare_web();
        let previous = entry
            .begin_navigation_issue(epoch)
            .map_err(|_| BrowserError::unavailable("view-identity-saturated"))?;
        if eligible && let Some(target) = target.as_ref() {
            entry.runtime.history.select(epoch, &current, target);
        }
        let uri_key = Some(state::navigation_uri_key(uri));
        Ok((entry.webview.clone(), previous, target, uri_key))
    });
    let (webview, previous, target, uri_key) = setup.ok_or_else(|| super::not_found("tab"))??;
    let returned = unsafe {
        if let Some(target) = target.as_ref() {
            webview.goToBackForwardListItem(target.item())
        } else {
            webview.reload()
        }
    };
    let missing = returned.is_none();
    bind_issued_result(inner, tab, &webview, returned, previous, uri_key)?;
    if missing {
        state::with_view(inner.id, tab, |entry| {
            if std::ptr::eq(&*entry.webview, &*webview) {
                entry.runtime.history.clear_selection();
            }
        });
        return Err(BrowserError::unavailable(if action == "reload" {
            "navigation-not-started"
        } else {
            "history-not-submitted"
        }));
    }
    Ok(())
}
