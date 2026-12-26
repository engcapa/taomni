//! An application-wide change is approved for one caller and one complete
//! set of scoped revisions. Scopes added, removed, edited or reordered while
//! a dialog is open cannot silently inherit that approval.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScopeSet(Vec<(String, String)>);
impl ScopeSet {
    pub fn new(mut entries: Vec<(String, String)>) -> Option<Self> {
        if entries.is_empty()
            || entries
                .iter()
                .any(|(id, revision)| id.is_empty() || revision.is_empty())
        {
            return None;
        }
        entries.sort();
        if entries.windows(2).any(|w| w[0].0 == w[1].0) {
            return None;
        }
        Some(Self(entries))
    }
}
struct Review {
    key: String,
    caller: String,
    resources: ScopeSet,
    at: Instant,
}
#[derive(Default)]
pub struct ReviewBook {
    pending: VecDeque<Review>,
}
impl ReviewBook {
    const TTL: Duration = Duration::from_secs(120);
    /// A dialog rechecks before save. Return its existing opaque operation only
    /// if caller, complete resource set, and original expiry still match.
    pub fn issue_or_reuse(
        &mut self,
        key: String,
        caller: &str,
        resources: ScopeSet,
        now: Instant,
    ) -> String {
        if let Some(review) = self.pending.iter().find(|r| {
            r.caller == caller
                && r.resources == resources
                && now.saturating_duration_since(r.at) < Self::TTL
        }) {
            return review.key.clone();
        }
        self.issue(key.clone(), caller, resources, now);
        key
    }
    pub fn issue(&mut self, key: String, caller: &str, resources: ScopeSet, now: Instant) {
        self.pending
            .retain(|r| r.key != key && now.saturating_duration_since(r.at) < Self::TTL);
        if self.pending.len() >= 16 {
            self.pending.pop_front();
        }
        self.pending.push_back(Review {
            key,
            caller: caller.into(),
            resources,
            at: now,
        });
    }
    pub fn consume(&mut self, key: &str, caller: &str, resources: &ScopeSet, now: Instant) -> bool {
        self.pending
            .retain(|r| now.saturating_duration_since(r.at) < Self::TTL);
        let Some(index) = self
            .pending
            .iter()
            .position(|r| r.key == key && r.caller == caller)
        else {
            return false;
        };
        self.pending
            .remove(index)
            .is_some_and(|review| review.resources == *resources)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn set(items: &[(&str, &str)]) -> ScopeSet {
        ScopeSet::new(
            items
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        )
        .unwrap()
    }
    #[test]
    fn exact_recheck_returns_same_operation_without_extending_deadline() {
        let s = set(&[("a", "1")]);
        let now = Instant::now();
        let mut b = ReviewBook::default();
        assert_eq!(b.issue_or_reuse("o1".into(), "main", s.clone(), now), "o1");
        assert_eq!(
            b.issue_or_reuse(
                "o2".into(),
                "main",
                s.clone(),
                now + Duration::from_secs(119)
            ),
            "o1"
        );
        assert_eq!(
            b.issue_or_reuse("o3".into(), "main", s, now + Duration::from_secs(120)),
            "o3"
        );
    }
    #[test]
    fn order_is_not_identity_or_revision() {
        assert_eq!(
            set(&[("b", "2"), ("a", "1")]),
            set(&[("a", "1"), ("b", "2")])
        );
        assert!(ScopeSet::new(vec![("a".into(), "1".into()), ("a".into(), "2".into())]).is_none());
        assert!(ScopeSet::new(vec![]).is_none());
    }
    #[test]
    fn issue_for_all_rejects_changed_missing_and_new_scopes() {
        let now = Instant::now();
        let approved = set(&[("a", "1"), ("b", "1")]);
        for changed in [
            set(&[("a", "1")]),
            set(&[("a", "1"), ("b", "2")]),
            set(&[("a", "1"), ("b", "1"), ("c", "1")]),
        ] {
            let mut b = ReviewBook::default();
            b.issue("op".into(), "main", approved.clone(), now);
            assert!(!b.consume("op", "main", &changed, now));
            assert!(!b.consume("op", "main", &approved, now));
        }
    }
    #[test]
    fn another_window_cannot_steal_an_approval_and_replay_is_rejected() {
        let now = Instant::now();
        let s = set(&[("a", "1")]);
        let mut b = ReviewBook::default();
        b.issue("o".into(), "main", s.clone(), now);
        assert!(!b.consume("o", "other", &s, now));
        assert!(b.consume("o", "main", &s, now));
        assert!(!b.consume("o", "main", &s, now));
        b.issue("expired".into(), "main", s.clone(), now);
        assert!(!b.consume("expired", "main", &s, now + Duration::from_secs(120)));
    }
}
