//! Optional QA facts from an original acknowledged transfer. No request identifiers,
//! addresses, actual field values, lengths, paths, or identities ever enter a fact.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Endpoint {
    Main,
    Detached,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Intake {
    NoOriginalReceipt,
    NoDrafts,
    WithDrafts,
}
impl Intake {
    pub(super) fn from_take(has_any: Option<bool>) -> Self {
        match has_any {
            None => Self::NoOriginalReceipt,
            Some(false) => Self::NoDrafts,
            Some(true) => Self::WithDrafts,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fact {
    Ack { with_drafts: bool, accepted: bool },
    Take(Intake),
}

pub(super) fn endpoint(label: &str) -> Option<Endpoint> {
    if label == "main" {
        Some(Endpoint::Main)
    } else if label.starts_with("browser-") {
        Some(Endpoint::Detached)
    } else {
        None
    }
}
fn next(counter: &AtomicU8) -> Option<u8> {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 24).then(|| n + 1)
        })
        .ok()
        .map(|old| old + 1)
}
pub(super) fn record(qa: bool, label: &str, fact: Fact) {
    if !cfg!(target_os = "windows")
        || !qa
        || std::env::var("TAOMNI_QA_WINDOWS_HANDOFF_TRACE").as_deref() != Ok("original-b004-v1")
        || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
        || std::env::var("RUNNER_OS").as_deref() != Ok("Windows")
    {
        return;
    }
    let Some(endpoint) = endpoint(label) else {
        return;
    };
    static COUNTS: [AtomicU8; 4] = [const { AtomicU8::new(0) }; 4];
    let slot = match (endpoint, fact) {
        (Endpoint::Main, Fact::Ack { .. }) => 0,
        (Endpoint::Detached, Fact::Take(_)) => 1,
        (Endpoint::Detached, Fact::Ack { .. }) => 2,
        (Endpoint::Main, Fact::Take(_)) => 3,
    };
    if let Some(n) = next(&COUNTS[slot]) {
        log::info!(target:"taomni::qa::browser_events","original QA transfer receipt: {endpoint:?} {fact:?} ordinal={n}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_endpoint_classes_and_closed_final_outcomes_are_retained() {
        assert_eq!(endpoint("main"), Some(Endpoint::Main));
        assert_eq!(
            endpoint("browser-original-fixture"),
            Some(Endpoint::Detached)
        );
        assert_eq!(endpoint("unknown"), None);
        assert_eq!(Intake::from_take(None), Intake::NoOriginalReceipt);
        assert_eq!(Intake::from_take(Some(false)), Intake::NoDrafts);
        assert_eq!(Intake::from_take(Some(true)), Intake::WithDrafts);
    }
    #[test]
    fn measurements_do_not_wrap_or_turn_absence_into_success() {
        let n = AtomicU8::new(0);
        for i in 1..=24 {
            assert_eq!(next(&n), Some(i));
        }
        assert_eq!(next(&n), None);
        let s = format!(
            "{:?}",
            Fact::Ack {
                with_drafts: true,
                accepted: false
            }
        );
        assert!(s.contains("accepted: false"));
    }
}
