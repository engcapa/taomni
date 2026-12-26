//! Per-physical-view navigation identity and lifetime. Pure rules: neither
//! a history submission nor its acknowledgement constitutes a document commit.
use std::collections::VecDeque;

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

    pub(super) fn is_retired(&self, id: u64) -> bool {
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
    pub(crate) fn begin_action_checked(
        &mut self,
        epoch: u64,
    ) -> Result<Option<ActiveNavigation>, ()> {
        if epoch != self.epoch || self.saturated {
            return Err(());
        }
        let previous = self.active.take();
        self.retire_id(previous.as_ref().and_then(|active| active.id));
        self.issued = false;
        self.candidate = None;
        Ok(previous)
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

    /// A redirect policy callback can leave a matching action pending even
    /// after the same WKNavigation commits. Allow only a title observation,
    /// never a new document, policy approval or history mutation.
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn pending_title_matches(
        &self,
        epoch: u64,
        observed: &str,
        committed: &str,
        pending: &str,
    ) -> bool {
        !self.saturated
            && !self.issued
            && !observed.is_empty()
            && observed == committed
            && observed == pending
            && self.committed_document_identity(epoch).is_some()
            && self.active.as_ref().and_then(|nav| nav.uri.as_deref()) == Some(observed)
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

#[cfg(test)]
mod action_tests {
    use super::*;

    #[test]
    fn a_live_empty_gate_can_submit_but_does_not_invent_a_document() {
        let mut gate = NavigationGate::new(4);
        assert_eq!(gate.begin_action_checked(4), Ok(None));
        assert!(gate.active().is_none());
        assert_eq!(gate.document_epoch(4), None);
    }

    #[test]
    fn rejected_action_does_not_mutate_another_epoch_or_a_saturated_view() {
        let mut gate = NavigationGate::new(4);
        assert!(gate.admit_start(4, 7, Some("https://example.org/a".into())));
        let before = gate.clone();
        assert_eq!(gate.begin_action_checked(3), Err(()));
        assert_eq!(gate, before);
        gate.saturate();
        let before = gate.clone();
        assert_eq!(gate.begin_action_checked(4), Err(()));
        assert_eq!(gate, before);
    }

    #[test]
    fn failed_native_call_only_restores_the_original_unreplaced_snapshot() {
        let mut gate = NavigationGate::new(4);
        assert!(gate.admit_start(4, 7, Some("https://example.org/a".into())));
        let previous = gate.begin_action_checked(4).unwrap().unwrap();
        assert!(gate.active().is_none());
        gate.restore_action(4, previous.clone());
        assert_eq!(gate.active(), Some(&previous));
        let previous = gate.begin_action_checked(4).unwrap().unwrap();
        assert!(gate.admit_start(4, 8, Some("https://example.org/b".into())));
        gate.restore_action(4, previous);
        assert_eq!(gate.active().and_then(|n| n.id), Some(8));
    }

    #[test]
    fn a_matching_redirect_can_publish_its_late_title_only_after_commit() {
        let a = "https://example.org/login";
        let b = "https://example.org/downloads";
        let mut gate = NavigationGate::new(1);
        assert!(gate.admit_start(1, 4, Some(a.into())));
        assert!(gate.admit_redirect(1, 4, Some(b.into())));
        assert!(!gate.pending_title_matches(1, b, b, b));
        assert_eq!(gate.accept_commit(1, Some(4)), Some(1));
        let before = gate.clone();
        assert!(gate.pending_title_matches(1, b, b, b));
        for (seen, committed, pending) in [(a, b, b), (b, a, b), (b, b, a), (a, a, a)] {
            assert!(!gate.pending_title_matches(1, seen, committed, pending));
        }
        assert_eq!(before, gate);
        assert!(gate.supersede(2));
        assert!(!gate.pending_title_matches(1, b, b, b));
        assert!(!gate.pending_title_matches(2, b, b, b));
    }
}
