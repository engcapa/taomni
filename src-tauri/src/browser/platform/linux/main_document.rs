//! WebKit's active URI is not evidence that a document was committed.
//!
//! On a fresh view a provisional failure rolls the active URI back to empty.
//! WebKitGTK publishes that property change before `load-failed`, then emits
//! `FINISHED` even though no document was committed. Keep the exact first
//! Core load alive for that failure callback, not for another request.

#[derive(Default)]
pub(super) struct Presence {
    committed: bool,
    provisional: Option<(u64, String)>,
    failed_empty: Option<u64>,
    retired_terminal: Option<u64>,
}

impl Presence {
    pub(super) fn started(&mut self, epoch: u64, explicit_target: Option<&str>) {
        self.failed_empty = None;
        self.retired_terminal = None;
        self.provisional = explicit_target
            .filter(|_| !self.committed)
            .map(|target| (epoch, target.to_owned()));
    }

    pub(super) fn redirected(&mut self) {
        // A redirected request is no longer the exact initial Core request.
        self.provisional = None;
    }

    pub(super) fn committed(&mut self) {
        // Even a rejected commit is a document, not a missing observation.
        self.committed = true;
        self.provisional = None;
        self.failed_empty = None;
        self.retired_terminal = None;
    }

    pub(super) fn failed(
        &mut self,
        epoch: u64,
        provisional: bool,
        failing_uri: &str,
        active_uri_missing: bool,
    ) -> bool {
        let exact = self
            .provisional
            .take()
            .is_some_and(|(started, target)| started == epoch && target == failing_uri);
        let failed_empty = !self.committed && provisional && exact && active_uri_missing;
        if failed_empty {
            self.failed_empty = Some(epoch);
        }
        failed_empty
    }

    pub(super) fn retired_failure(&mut self, next_epoch: u64, next_uri: &str, failing_uri: &str) {
        if !self.committed
            && next_uri != failing_uri
            && self
                .provisional
                .as_ref()
                .is_some_and(|(previous, target)| *previous < next_epoch && target == failing_uri)
        {
            self.retired_terminal = Some(next_epoch);
        }
    }

    pub(super) fn absent_observation(&self, epoch: u64, raw: &str, awaiting_start: bool) -> bool {
        self.absent_at_finish(epoch, raw)
            || (!self.committed
                && raw.is_empty()
                && (awaiting_start
                    || self
                        .provisional
                        .as_ref()
                        .is_some_and(|(owner, _)| *owner == epoch)))
    }

    pub(super) fn absent_at_finish(&self, epoch: u64, raw: &str) -> bool {
        !self.committed
            && raw.is_empty()
            && (self.retired_terminal == Some(epoch) || self.failed_empty == Some(epoch))
    }

    pub(super) fn finished(&mut self) {
        self.provisional = None;
        self.retired_terminal = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str = "http://localhost:49152/first";

    #[test]
    fn empty_property_before_owned_failure_is_not_a_commit() {
        let mut state = Presence::default();
        state.started(1, Some(ORIGINAL));
        assert!(state.absent_observation(1, "", false));
        // An unexplained FINISHED is still rejected: wait only for a real failure.
        assert!(!state.absent_at_finish(1, ""));
        assert!(state.failed(1, true, ORIGINAL, true));
        assert!(state.absent_at_finish(1, ""));
        state.finished();
        assert!(state.absent_observation(1, "", false));
        assert!(!state.absent_observation(2, "", false));

        state.started(2, Some(ORIGINAL));
        assert!(!state.absent_at_finish(2, ""));
        state.committed();
        assert!(!state.absent_observation(2, "", false));
    }

    #[test]
    fn retired_finish_does_not_destroy_a_queued_explicit_start_on_a_fresh_view() {
        let mut state = Presence::default();
        state.started(1, Some(ORIGINAL));
        const NEXT: &str = "http://localhost:49152/next";
        assert!(state.absent_observation(2, "", true));
        assert!(!state.absent_at_finish(2, ""));
        state.retired_failure(2, ORIGINAL, ORIGINAL);
        state.retired_failure(2, NEXT, NEXT);
        assert!(!state.absent_at_finish(2, ""));
        state.retired_failure(2, NEXT, ORIGINAL);
        assert!(state.absent_at_finish(2, ""));
        state.finished();
        assert!(!state.absent_at_finish(2, ""));
        state.started(2, Some(NEXT));
        assert!(state.absent_observation(2, "", false));
        assert!(!state.absent_at_finish(2, ""));
    }

    #[test]
    fn no_exception_for_nonempty_uris_or_a_view_that_has_seen_a_commit() {
        let mut state = Presence::default();
        state.started(1, Some(ORIGINAL));
        for raw in ["about:blank", "about:srcdoc", "file:///", " ", ORIGINAL] {
            assert!(!state.absent_observation(1, raw, true));
            assert!(!state.absent_at_finish(1, raw));
        }
        state.committed();
        state.started(2, Some(ORIGINAL));
        assert!(!state.absent_observation(2, "", true));
        assert!(!state.failed(2, true, ORIGINAL, true));
        assert!(!state.absent_at_finish(2, ""));
    }

    #[test]
    fn cannot_claim_a_failure_for_a_different_target_phase_or_epoch() {
        for (epoch, provisional, uri, missing) in [
            (2, true, ORIGINAL, true),
            (1, false, ORIGINAL, true),
            (1, true, "http://localhost:49152/other", true),
            (1, true, ORIGINAL, false),
        ] {
            let mut state = Presence::default();
            state.started(1, Some(ORIGINAL));
            assert!(!state.failed(epoch, provisional, uri, missing));
            assert!(!state.absent_at_finish(epoch, ""));
        }
        let mut state = Presence::default();
        state.started(1, Some(ORIGINAL));
        state.redirected();
        assert!(!state.failed(1, true, ORIGINAL, true));
        state.started(2, None);
        assert!(!state.absent_observation(2, "", false));
    }
}
