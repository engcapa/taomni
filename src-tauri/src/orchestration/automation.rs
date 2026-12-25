//! Automation triggers: Cron/DST, webhook dedupe, and PR babysit 10/8 threshold (§10.1, T10–T11 / TASK-21).

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const PR_BABYSIT_MAX_ITERATIONS: u32 = 10;
pub const PR_BABYSIT_MAX_CONSECUTIVE_FAILURES: u32 = 8;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestLink {
    pub host: String,
    pub repo_id: String,
    pub number: u64,
    pub head_oid: String,
    pub base_ref: String,
    pub last_seen_ms: i64,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrBabysitState {
    pub pr_key: String,
    pub iterations: u32,
    pub consecutive_read_failures: u32,
    pub paused: bool,
    pub pause_reason: Option<String>,
}

impl PrBabysitState {
    pub fn new(pr_key: impl Into<String>) -> Self {
        Self {
            pr_key: pr_key.into(),
            iterations: 0,
            consecutive_read_failures: 0,
            paused: false,
            pause_reason: None,
        }
    }

    /// Record a comment-only babysit wake; pauses automatically after 10 consecutive comment-only wakes (T10–T11).
    pub fn record_comment_only_wake(&mut self) -> Result<(), OrchestrationError> {
        self.record_iteration()
    }

    /// Record real PR progress (head change, check transition, conflict/queue change): resets comment-only streak to 0!
    pub fn record_progress_wake(&mut self) -> Result<(), OrchestrationError> {
        if self.paused {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.babysitPaused",
            ));
        }
        self.consecutive_read_failures = 0;
        self.iterations = 0;
        Ok(())
    }

    /// Record a comment-only iteration; pauses automatically at 10 consecutive comment-only iterations (T11 / AC-14).
    pub fn record_iteration(&mut self) -> Result<(), OrchestrationError> {
        if self.paused {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.babysitPaused",
            ));
        }
        self.consecutive_read_failures = 0;
        self.iterations += 1;
        if self.iterations >= PR_BABYSIT_MAX_ITERATIONS {
            self.paused = true;
            self.pause_reason = Some("max_iterations_reached".into());
        }
        Ok(())
    }

    /// Record a read failure; pauses automatically at 8 consecutive failures (T11 / AC-14).
    pub fn record_read_failure(&mut self) {
        self.consecutive_read_failures += 1;
        if self.consecutive_read_failures >= PR_BABYSIT_MAX_CONSECUTIVE_FAILURES {
            self.paused = true;
            self.pause_reason = Some("consecutive_read_failures".into());
        }
    }
}

/// Deduplicates webhook deliveries and enforces single active trigger per key (§10.1 / T10).
#[derive(Debug, Default)]
pub struct TriggerDeduplicator {
    seen_deliveries: HashSet<String>,
    last_fired_slot: HashMap<String, i64>,
}

impl TriggerDeduplicator {
    /// Accept a webhook delivery ID once; duplicates are silently skipped (returns `false`).
    pub fn accept_webhook(&mut self, delivery_id: &str) -> bool {
        self.seen_deliveries.insert(delivery_id.to_string())
    }

    /// Accept a scheduled cron slot once per `(job_id, canonical_utc_slot_sec)` so DST fall-back never double-fires.
    pub fn accept_cron_slot(&mut self, job_id: &str, canonical_utc_slot_sec: i64) -> bool {
        if self.last_fired_slot.get(job_id).copied() == Some(canonical_utc_slot_sec) {
            return false;
        }
        self.last_fired_slot
            .insert(job_id.to_string(), canonical_utc_slot_sec);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_and_cron_dst_dedupe_prevent_duplicate_fires() {
        let mut dedup = TriggerDeduplicator::default();
        assert!(dedup.accept_webhook("wh-001"));
        assert!(!dedup.accept_webhook("wh-001"));
        assert!(dedup.accept_cron_slot("nightly", 1_762_000_000));
        assert!(!dedup.accept_cron_slot("nightly", 1_762_000_000));
        assert!(dedup.accept_cron_slot("nightly", 1_762_086_400));
    }

    #[test]
    fn pr_babysit_pauses_at_10_iterations_or_8_failures() {
        let mut st = PrBabysitState::new("org/repo#42");
        for _ in 0..9 {
            st.record_iteration().unwrap();
            assert!(!st.paused);
        }
        st.record_iteration().unwrap();
        assert!(st.paused);
        assert_eq!(st.pause_reason.as_deref(), Some("max_iterations_reached"));
        assert!(st.record_iteration().is_err());

        let mut st2 = PrBabysitState::new("org/repo#43");
        for _ in 0..7 {
            st2.record_read_failure();
            assert!(!st2.paused);
        }
        st2.record_read_failure();
        assert!(st2.paused);
        assert_eq!(
            st2.pause_reason.as_deref(),
            Some("consecutive_read_failures")
        );
    }
}
