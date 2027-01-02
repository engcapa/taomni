//! A launch intent can arrive while the supervisor is sampling the Job. A
//! census begun before that intent cannot establish that the child is absent.
//! This clock runs under the engine lock, never authorizing any frame or IPC.
use std::time::{Duration, Instant};

// Keep the Job list and departure checks executable on non-Windows builders.
#[cfg(all(test, not(windows)))]
#[path = "census/members.rs"]
mod members;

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

// A process handle can signal before the Job enumerator drops its PID.
// Share the original 100 ms across both observations. No retry can reset it.
// A true result requests a complete new census, never direct admission.
pub(super) fn departed(
    prior: Option<u8>,
    signalled: impl FnOnce(u32) -> bool,
    mut member: impl FnMut() -> std::io::Result<bool>,
    now: impl Fn() -> Instant,
    sleep: impl Fn(Duration),
) -> std::io::Result<bool> {
    const BUDGET_MS: u32 = 100;
    let until = now() + Duration::from_millis(BUDGET_MS.into());
    if prior != Some(b'r') || !signalled(BUDGET_MS) {
        return Ok(false);
    }
    while now() < until {
        let present = member()?;
        let remaining = until.saturating_duration_since(now());
        if remaining.is_zero() {
            return Ok(false);
        }
        if !present {
            return Ok(true);
        }
        sleep(remaining.min(Duration::from_millis(2)));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn departure_needs_both_a_pinned_renderer_exit_and_job_removal_within_one_budget() {
        use std::cell::Cell;
        let now = Cell::new(Instant::now());
        let advance = |d| now.set(now.get() + d);
        for prior in [
            None,
            Some(b'g'),
            Some(b'n'),
            Some(b's'),
            Some(b'a'),
            Some(b'v'),
        ] {
            assert!(
                !departed(
                    prior,
                    |_| unreachable!(),
                    || unreachable!(),
                    || now.get(),
                    advance
                )
                .unwrap()
            );
        }
        assert!(
            !departed(
                Some(b'r'),
                |_| false,
                || unreachable!(),
                || now.get(),
                advance
            )
            .unwrap()
        );
        assert!(
            departed(
                Some(b'r'),
                |_| true,
                || Err(std::io::ErrorKind::PermissionDenied.into()),
                || now.get(),
                advance
            )
            .is_err()
        );
        assert!(
            !departed(
                Some(b'r'),
                |limit| {
                    advance(Duration::from_millis(limit.into()));
                    true
                },
                || unreachable!("do not begin a new Job query at the deadline"),
                || now.get(),
                advance
            )
            .unwrap()
        );
        for (holds, expected) in [(0, true), (2, true), (3, false), (1000, false)] {
            let start = now.get();
            let mut calls = 0;
            let observed = departed(
                Some(b'r'),
                |limit| {
                    assert_eq!(limit, 100);
                    advance(Duration::from_millis(95));
                    true
                },
                || {
                    calls += 1;
                    Ok(calls <= holds)
                },
                || now.get(),
                advance,
            )
            .unwrap();
            assert_eq!(observed, expected);
            assert!(now.get() - start <= Duration::from_millis(100));
        }
    }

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
