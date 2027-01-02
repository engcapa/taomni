//! A stalled comparison install can be killed before a final receipt exists.
//! Log entry into each phase using the same monotonic origin. Never log caller
//! strings, paths, signatures, digests, manifests or failure details here.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub(in crate::plugin) enum Phase {
    AuthenticateSnapshot,
    Extract,
    AwaitRegistry,
    CheckExisting,
    CheckSource,
    CopyTree,
    CheckCopy,
    PersistProof,
    CheckStaged,
    SyncTree,
    PublishVersion,
    VerifyInstalled,
    Activate,
    Rescan,
    Activated,
    Closed,
}

#[derive(Debug)]
pub(in crate::plugin) struct InstallTiming(Option<Instant>);

impl InstallTiming {
    pub(super) fn start(comparison_pin: bool, qa: bool) -> Self {
        let enabled = comparison_pin && super::compat::browser_profile(qa);
        Self(enabled.then(Instant::now))
    }

    pub(in crate::plugin) fn enter(&self, phase: Phase) {
        if let Some(start) = self.0 {
            log::info!(target: "taomni::qa::browser_install", "{}", event(phase, start.elapsed()));
        }
    }
}

impl Drop for InstallTiming {
    fn drop(&mut self) {
        // This also fires after a rejected package. Only Activated denotes
        // successful activation, and neither event is an admission receipt.
        self.enter(Phase::Closed);
    }
}

fn event(phase: Phase, elapsed: Duration) -> String {
    format!("phase={phase:?} elapsed_ms={}", elapsed.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracing_requires_both_the_comparison_verifier_and_its_qa_profile() {
        for (pinned, qa) in [(false, false), (false, true), (true, false)] {
            assert!(InstallTiming::start(pinned, qa).0.is_none());
        }
        assert_eq!(
            InstallTiming::start(true, true).0.is_some(),
            super::super::compat::browser_profile(true)
        );
    }

    #[test]
    fn events_have_only_a_fixed_phase_and_monotonic_elapsed_milliseconds() {
        assert_eq!(
            event(Phase::VerifyInstalled, Duration::from_micros(1_234_999)),
            "phase=VerifyInstalled elapsed_ms=1234"
        );
        assert_eq!(
            event(Phase::Closed, Duration::ZERO),
            "phase=Closed elapsed_ms=0"
        );
    }
}
