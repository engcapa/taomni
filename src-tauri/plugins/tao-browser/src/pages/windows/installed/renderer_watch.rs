//! A launch intent can arrive while the supervisor is sampling the Job. A
//! census begun before that intent cannot establish that the child is absent.
//! This clock runs under the engine lock, never authorizing any frame or IPC.
use std::time::{Duration, Instant};

const MISSING: Duration = Duration::from_millis(900);
const LOCKDOWN: Duration = Duration::from_secs(4);

pub(super) struct Audit {
    start: Instant,
    prior: usize,
    missing: Option<Instant>,
}

impl Audit {
    pub(super) fn new(start: Instant, prior: usize) -> Self {
        Self {
            start,
            prior,
            missing: None,
        }
    }

    pub(super) fn intent(&mut self, received: Instant) {
        // Neither a second announcement nor repeated snapshots renew a gap.
        self.missing.get_or_insert(received);
    }

    // Return true only when there is no pending renderer and the control
    // pipe stayed quiet. Recheck every other role on retries.
    pub(super) fn complete(
        &mut self,
        announced: usize,
        observed: usize,
        settling: usize,
        more: bool,
        now: Instant,
    ) -> Result<bool, &'static str> {
        let limit = renderer_limit(announced, observed, settling)?;
        if announced == observed && !more {
            return Ok(true);
        }
        let elapsed = now.duration_since(self.start);
        if limit == LOCKDOWN {
            // Every outstanding process has now been pinned. Only a genuinely
            // new intent can start a new gap. Never extend the audit ceiling.
            self.missing = None;
            if elapsed >= LOCKDOWN {
                return Err("renderer-settle");
            }
        } else {
            // Do not charge a new renderer for the time spent sampling before
            // its intent arrived. A gap already present at initial admission
            // must still count from the very start, even after another intent.
            if self.prior > observed + settling {
                self.missing = Some(self.start);
            }
            let since = *self.missing.get_or_insert(self.start);
            if now.duration_since(since) >= limit || elapsed >= LOCKDOWN {
                return Err(if announced == observed {
                    "renderer-rescan"
                } else {
                    "renderer-missing"
                });
            }
        }
        Ok(false)
    }
}

// A live renderer pinned in our Job can need the same time as the GPU
// and network service to finish startup. A missing or unannounced process
// never benefits from that token-verification window.
fn renderer_limit(
    announced: usize,
    observed: usize,
    settling: usize,
) -> Result<Duration, &'static str> {
    let remaining = announced
        .checked_sub(observed)
        .ok_or("renderer-unannounced")?;
    if settling > remaining {
        return Err("renderer-unannounced");
    }
    Ok(if settling != 0 && settling == remaining {
        LOCKDOWN
    } else {
        MISSING
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_pinned_pending_renderers_can_use_the_token_startup_interval() {
        assert_eq!(renderer_limit(2, 1, 1).unwrap(), Duration::from_secs(4));
        assert_eq!(renderer_limit(2, 0, 2).unwrap(), Duration::from_secs(4));
        assert_eq!(renderer_limit(2, 0, 1).unwrap(), Duration::from_millis(900));
        assert_eq!(renderer_limit(2, 1, 0).unwrap(), Duration::from_millis(900));
        assert!(renderer_limit(0, 0, 1).is_err());
        assert!(renderer_limit(1, 1, 1).is_err());
        assert!(renderer_limit(0, 1, 0).is_err());
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn intent_received_during_a_long_snapshot_requires_a_fresh_census() {
        let start = Instant::now();
        let mut audit = Audit::new(start, 0);
        audit.intent(after(start, 1250));
        assert_eq!(audit.complete(2, 1, 0, true, after(start, 1251)), Ok(false));
        assert_eq!(
            audit.complete(2, 1, 1, false, after(start, 1550)),
            Ok(false)
        );
        assert_eq!(audit.complete(2, 2, 0, false, after(start, 1575)), Ok(true));

        let mut same_snapshot = Audit::new(start, 1);
        same_snapshot.intent(after(start, 1250));
        assert_eq!(
            same_snapshot.complete(2, 2, 0, true, after(start, 1251)),
            Ok(false)
        );
        assert_eq!(
            same_snapshot.complete(2, 2, 0, false, after(start, 1270)),
            Ok(true)
        );
    }

    #[test]
    fn another_signal_does_not_extend_a_missing_process_deadline() {
        let start = Instant::now();
        let mut audit = Audit::new(start, 0);
        audit.intent(after(start, 1250));
        assert_eq!(audit.complete(2, 1, 0, true, after(start, 1251)), Ok(false));
        audit.intent(after(start, 2100));
        assert_eq!(audit.complete(3, 1, 1, true, after(start, 2149)), Ok(false));
        assert_eq!(
            audit.complete(3, 1, 1, false, after(start, 2150)),
            Err("renderer-missing")
        );
        let mut earlier = Audit::new(start, 1);
        earlier.intent(after(start, 800));
        assert_eq!(
            earlier.complete(2, 0, 0, true, after(start, 900)),
            Err("renderer-missing")
        );
    }

    #[test]
    fn late_launches_and_pinned_tokens_never_extend_the_entire_audit() {
        let start = Instant::now();
        let mut audit = Audit::new(start, 0);
        audit.intent(start);
        assert_eq!(
            audit.complete(1, 0, 1, false, after(start, 3900)),
            Ok(false)
        );
        audit.intent(after(start, 3910));
        assert_eq!(audit.complete(2, 0, 1, true, after(start, 3999)), Ok(false));
        assert_eq!(
            audit.complete(2, 0, 1, false, after(start, 4000)),
            Err("renderer-missing")
        );
        assert_eq!(
            audit.complete(2, 0, 2, false, after(start, 4000)),
            Err("renderer-settle")
        );
        assert_eq!(
            audit.complete(2, 2, 1, true, start),
            Err("renderer-unannounced")
        );
        assert_eq!(
            audit.complete(2, 3, 0, false, start),
            Err("renderer-unannounced")
        );
        assert_eq!(
            audit.complete(2, 2, 0, true, after(start, 900)),
            Err("renderer-rescan")
        );
    }
}
