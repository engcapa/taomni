//! Pure view/navigation identity lifetime rules shared by native adapters.
//!
//! A view generation (`view_epoch`) and an admitted navigation identity are
//! separate: reusing an idempotent request keeps both, while a superseding
//! request retires the old admitted identity before native calls. Retired
//! native ids are remembered so late callbacks cannot be rebound to a newer
//! request. Non-wasm callbacks without a native navigation id
//! (SourceChanged/KVO) must pass an explicit document gate, and unknown ids
//! are never accepted as commits.

use std::collections::VecDeque;

mod ids;
pub(crate) use ids::{
    MAX_TRACKED_NAVIGATIONS, NavigationIdTable, NavigationRegistration, NavigationRegistrationKind,
    PolicyIntent, PolicyIntentTable, ResponseExpectation, ResponseExpectationTable, ViewOrigin,
};

const MAX_RETIRED_IDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActiveNavigation {
    pub id: Option<u64>,
    pub epoch: u64,
    pub uri: Option<String>,
    pub committed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceDecision {
    Accept { epoch: u64, newly_committed: bool },
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NavigationGate {
    epoch: u64,
    active: Option<ActiveNavigation>,
    /// Native navigation ids retired by supersede/action/failure. Bounded so a
    /// long-lived view cannot grow without limit, while recent late callbacks
    /// stay rejected.
    retired_ids: VecDeque<u64>,
    /// A native load call is in progress and may synchronously call back
    /// before returning its navigation identity.
    issued: bool,
    /// Identity reported synchronously by didStart during an in-progress load.
    candidate: Option<u64>,
    /// Sticky identity saturation: no new navigation attribution is accepted
    /// until a controlled physical-view rebuild constructs a new gate.
    saturated: bool,
    /// Highest logical id observed in this view generation. Logical ids are
    /// monotonic, so an old id whose retired tombstone left the bounded recent
    /// list can never be re-admitted as a new navigation.
    highest_id: u64,
}

impl NavigationGate {
    pub(crate) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            active: None,
            retired_ids: VecDeque::new(),
            issued: false,
            candidate: None,
            saturated: false,
            highest_id: 0,
        }
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn saturate(&mut self) {
        self.saturated = true;
    }

    pub(crate) fn is_saturated(&self) -> bool {
        self.saturated
    }

    pub(crate) fn retire_known(&mut self, id: u64) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.id == Some(id))
        {
            self.active = None;
        }
        self.retire_id(Some(id));
    }

    pub(crate) fn active(&self) -> Option<&ActiveNavigation> {
        self.active.as_ref()
    }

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
            .active
            .as_ref()
            .filter(|x| x.id == Some(id) && x.epoch == epoch && epoch == self.epoch)?;
        let target = super::decide::validate_target_url(nav.uri.as_deref()?).ok()?;
        if let Some(actual) = reported {
            if super::decide::validate_target_url(actual).ok().as_deref() != Some(target.as_str()) {
                return None;
            }
        }
        Some(target)
    }

    pub(crate) fn active_id(&self) -> Option<u64> {
        self.active.as_ref().and_then(|active| active.id)
    }

    fn retire_id(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            if !self.retired_ids.contains(&id) {
                self.retired_ids.push_back(id);
                while self.retired_ids.len() > MAX_RETIRED_IDS {
                    self.retired_ids.pop_front();
                }
            }
        }
    }

    fn unretire_id(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            self.retired_ids.retain(|existing| *existing != id);
        }
    }

    fn is_retired(&self, id: u64) -> bool {
        self.retired_ids.contains(&id)
    }

    /// A new Core view/request epoch retires any prior admitted navigation.
    /// The same epoch is idempotent and preserves queued current events.
    pub(crate) fn supersede(&mut self, epoch: u64) -> bool {
        if epoch == self.epoch {
            return false;
        }
        let old_id = self.active.as_ref().and_then(|active| active.id);
        self.retire_id(old_id);
        self.epoch = epoch;
        self.active = None;
        self.issued = false;
        self.candidate = None;
        true
    }

    /// Retire the current navigation identity before a new explicit request
    /// in the same view generation (reload/back/forward or new navigation).
    pub(crate) fn retire_active(&mut self) {
        let old_id = self.active.take().and_then(|active| active.id);
        self.retire_id(old_id);
        self.issued = false;
        self.candidate = None;
    }

    /// Reserve issue for a native load that can synchronously call back before
    /// returning its navigation identity. Returns the prior active identity so
    /// a no-op/native error can restore it.
    pub(crate) fn begin_issue_checked(
        &mut self,
        epoch: u64,
    ) -> Result<Option<ActiveNavigation>, ()> {
        if epoch != self.epoch || self.saturated {
            return Err(());
        }
        let previous = self.active.take();
        self.retire_id(previous.as_ref().and_then(|active| active.id));
        self.issued = true;
        self.candidate = None;
        Ok(previous)
    }

    pub(crate) fn begin_issue(&mut self, epoch: u64) -> Option<ActiveNavigation> {
        self.begin_issue_checked(epoch).ok().flatten()
    }

    /// Windows-style explicit action where callbacks carry the new id directly
    /// and no returned navigation object binds an issued identity.
    pub(crate) fn begin_action(&mut self, epoch: u64) -> Option<ActiveNavigation> {
        if epoch != self.epoch || self.saturated {
            return None;
        }
        let previous = self.active.take();
        self.retire_id(previous.as_ref().and_then(|active| active.id));
        self.issued = false;
        self.candidate = None;
        previous
    }

    pub(crate) fn restore_issue(&mut self, epoch: u64, previous: ActiveNavigation) {
        if epoch == self.epoch && self.active.is_none() && !self.saturated {
            self.unretire_id(previous.id);
            self.active = Some(previous);
            self.issued = false;
            self.candidate = None;
        }
    }

    pub(crate) fn restore_action(&mut self, epoch: u64, previous: ActiveNavigation) {
        self.restore_issue(epoch, previous);
    }

    /// Native load returned no navigation object and no prior identity can be
    /// restored (or a synchronous candidate must not be kept): fail closed by
    /// retiring any candidate/active identity and clearing the issue window.
    pub(crate) fn abort_issue(&mut self, epoch: u64) {
        if epoch != self.epoch {
            return;
        }
        let id = self.active.take().and_then(|active| active.id);
        self.retire_id(id);
        self.issued = false;
        self.candidate = None;
    }

    /// Bind the navigation object returned by `loadRequest`/`reload`/etc.
    pub(crate) fn finish_issue(&mut self, epoch: u64, id: u64, uri: Option<String>) -> bool {
        if epoch != self.epoch || self.saturated {
            return false;
        }
        self.issued = false;
        let candidate = self.candidate.take();
        let known_current = self.active_id() == Some(id) || candidate == Some(id);
        if !known_current && id <= self.highest_id {
            return false;
        }
        self.highest_id = self.highest_id.max(id);
        if self.is_retired(id) || candidate.is_some_and(|candidate| candidate != id) {
            if let Some(active) = self.active.take() {
                self.retire_id(active.id);
            }
            return false;
        }
        let same_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.epoch == epoch && active.id == Some(id));
        let committed = same_active && self.active.as_ref().is_some_and(|active| active.committed);
        self.active = Some(ActiveNavigation {
            id: Some(id),
            epoch,
            uri,
            committed,
        });
        true
    }

    pub(crate) fn admit_start(&mut self, epoch: u64, id: u64, uri: Option<String>) -> bool {
        if epoch != self.epoch || self.is_retired(id) || self.saturated {
            return false;
        }
        let known_current =
            self.active_id() == Some(id) || (self.issued && self.candidate == Some(id));
        if !known_current && id <= self.highest_id {
            return false;
        }
        self.highest_id = self.highest_id.max(id);
        if self.issued {
            if let Some(candidate) = self.candidate {
                if candidate != id {
                    return false;
                }
            } else {
                self.candidate = Some(id);
            }
            let committed = self
                .active
                .as_ref()
                .is_some_and(|active| active.id == Some(id) && active.committed);
            self.active = Some(ActiveNavigation {
                id: Some(id),
                epoch,
                uri,
                committed,
            });
            return true;
        }
        if let Some(active) = self.active.as_ref() {
            if active.epoch != epoch {
                return false;
            }
            if active.id == Some(id) {
                if uri.is_some() {
                    if let Some(current) = self.active.as_mut() {
                        current.uri = uri;
                    }
                }
                return true;
            }
            if !active.committed {
                return false;
            }
            let old_id = active.id;
            self.retire_id(old_id);
            self.active = Some(ActiveNavigation {
                id: Some(id),
                epoch,
                uri,
                committed: false,
            });
            return true;
        }
        self.active = Some(ActiveNavigation {
            id: Some(id),
            epoch,
            uri,
            committed: false,
        });
        true
    }

    pub(crate) fn admit_redirect(&mut self, epoch: u64, id: u64, uri: Option<String>) -> bool {
        if epoch != self.epoch || self.is_retired(id) {
            return false;
        }
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        if active.epoch != epoch || active.committed || active.id != Some(id) {
            return false;
        }
        active.uri = uri;
        true
    }

    pub(crate) fn accept_completion(&self, epoch: u64, id: Option<u64>) -> Option<u64> {
        if epoch != self.epoch {
            return None;
        }
        let id = id?;
        if self.is_retired(id) {
            return None;
        }
        let active = self.active.as_ref()?;
        (active.epoch == epoch && active.id == Some(id)).then_some(epoch)
    }

    /// Apply a terminal completion with the verified native navigation id.
    /// Success commits the admitted document so a subsequent navigation is
    /// allowed even when the platform emits no SourceChanged (reload/same URL).
    /// Failure/cancellation retires the identity and clears the active slot so
    /// a later new navigation is not blocked by a terminal failed request.
    pub(crate) fn complete_navigation(
        &mut self,
        epoch: u64,
        id: Option<u64>,
        success: bool,
    ) -> Option<u64> {
        if epoch != self.epoch {
            return None;
        }
        let id = id?;
        if self.is_retired(id) {
            return None;
        }
        let matches = self
            .active
            .as_ref()
            .is_some_and(|active| active.epoch == epoch && active.id == Some(id));
        if !matches {
            return None;
        }
        if success {
            if let Some(active) = self.active.as_mut() {
                active.committed = true;
            }
        } else {
            self.active = None;
            self.retire_id(Some(id));
        }
        Some(epoch)
    }

    pub(crate) fn accept_commit(&mut self, epoch: u64, id: Option<u64>) -> Option<u64> {
        if epoch != self.epoch {
            return None;
        }
        let id = id?;
        if self.is_retired(id) {
            return None;
        }
        let active = self.active.as_mut()?;
        if active.epoch != epoch || active.id != Some(id) {
            return None;
        }
        active.committed = true;
        Some(epoch)
    }

    pub(crate) fn accept_finish(&mut self, epoch: u64, id: Option<u64>) -> Option<u64> {
        self.accept_commit(epoch, id)
    }

    /// Admitted document/navigation epoch for events that are not completion
    /// identities (title/history/permission/download intake).
    pub(crate) fn document_epoch(&self, epoch: u64) -> Option<u64> {
        self.document_navigation_id(epoch).map(|_| epoch)
    }

    /// Admitted document identity (view epoch, native navigation id) for
    /// non-id-bearing events and download intake binding.
    pub(crate) fn document_identity(&self, epoch: u64) -> Option<(u64, u64)> {
        self.document_navigation_id(epoch).map(|id| (epoch, id))
    }

    pub(crate) fn committed_document_identity(&self, epoch: u64) -> Option<(u64, u64)> {
        let id = self.document_navigation_id(epoch)?;
        let active = self.active.as_ref()?;
        active.committed.then_some((epoch, id))
    }

    pub(crate) fn document_navigation_id(&self, epoch: u64) -> Option<u64> {
        if epoch != self.epoch {
            return None;
        }
        let active = self.active.as_ref()?;
        let id = active.id?;
        (active.epoch == epoch && !self.is_retired(id)).then_some(id)
    }

    /// Gate a non-id-bearing URI observation (KVO): a committed document can
    /// update its same-document URL, while a provisional document must match
    /// the admitted target URI.
    pub(crate) fn allow_page_uri(&self, epoch: u64, uri_key: &str) -> Option<u64> {
        if epoch != self.epoch {
            return None;
        }
        let active = self.active.as_ref()?;
        let id = active.id?;
        if active.epoch != epoch || self.is_retired(id) {
            return None;
        }
        (active.committed || active.uri.as_deref() == Some(uri_key)).then_some(epoch)
    }

    /// Gate a non-id-bearing SourceChanged observation against the admitted
    /// document. A new document must match the admitted URI and commit once;
    /// a same-document change is accepted only after that commit.
    pub(crate) fn accept_source_change(
        &mut self,
        epoch: u64,
        is_new_document: bool,
        uri_key: &str,
    ) -> SourceDecision {
        if epoch != self.epoch {
            return SourceDecision::Ignore;
        }
        let Some(id) = self.active.as_ref().and_then(|active| active.id) else {
            return SourceDecision::Ignore;
        };
        if self.is_retired(id) {
            return SourceDecision::Ignore;
        }
        let Some(active) = self.active.as_mut() else {
            return SourceDecision::Ignore;
        };
        if active.epoch != epoch || active.id != Some(id) {
            return SourceDecision::Ignore;
        }
        if is_new_document {
            if active.committed || active.uri.as_deref() != Some(uri_key) {
                return SourceDecision::Ignore;
            }
            active.committed = true;
            SourceDecision::Accept {
                epoch,
                newly_committed: true,
            }
        } else if active.committed {
            SourceDecision::Accept {
                epoch,
                newly_committed: false,
            }
        } else {
            SourceDecision::Ignore
        }
    }

    /// Accept a failure only for the currently admitted identity. Unknown,
    /// retired or unbound ids are rejected; policy allow/cancel flags and URL
    /// equality are never identities. An accepted failure terminates the
    /// active identity so a later explicit navigation can start cleanly.
    pub(crate) fn accept_failure(&mut self, epoch: u64, id: Option<u64>) -> Option<u64> {
        if epoch != self.epoch {
            return None;
        }
        let id = id?;
        if self.is_retired(id) {
            return None;
        }
        let matches = self
            .active
            .as_ref()
            .is_some_and(|active| active.epoch == epoch && active.id == Some(id));
        if !matches {
            return None;
        }
        self.active = None;
        self.retire_id(Some(id));
        Some(epoch)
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
