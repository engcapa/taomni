//! Keep TAP paused across a transient /proc race at the final F barrier.
//! This is the same census and deadline as during page creation. A missing
//! role, ownership mismatch or expired audit cannot become an orderly exit.
use std::{
    io, thread,
    time::{Duration, Instant},
};

pub(super) const WINDOW: Duration = Duration::from_millis(750);

pub(super) fn pending_audit(since: Option<Instant>, now: Instant, poll: Duration) -> bool {
    since.is_some_and(|at| now.saturating_duration_since(at) >= poll)
}

pub(super) fn transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::WouldBlock
    ) || error.raw_os_error() == Some(libc::ESRCH)
}

// A successful walk can itself take the remaining budget. In particular,
// the OS may deschedule the monitor during /proc I/O. Never use a late
// result to resume traffic or acknowledge the shutdown barrier.
pub(super) fn bounded(
    since: Option<Instant>,
    reason: &'static str,
    audit: impl FnOnce() -> io::Result<()>,
    now: impl Fn() -> Instant,
) -> io::Result<()> {
    let Some(start) = since else {
        return audit();
    };
    let expired = || now().saturating_duration_since(start) >= WINDOW;
    if expired() {
        return Err(io::Error::other(reason));
    }
    let result = audit();
    if result.as_ref().is_err_and(|error| !transient(error)) {
        return result;
    }
    if expired() {
        return Err(io::Error::other(reason));
    }
    result
}

pub(super) fn finish_paused(
    at: Instant,
    mut audit: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    loop {
        match bounded(
            Some(at),
            "browser-incomplete-shutdown-census",
            &mut audit,
            Instant::now,
        ) {
            Err(error) if transient(&error) => thread::sleep(Duration::from_millis(10)),
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_complete_tree_must_arrive_before_the_original_pause_expires() {
        use std::cell::Cell;
        let start = Instant::now();
        let clock = Cell::new(start);
        let tick = Duration::from_nanos(1);
        let reason = "browser-incomplete-live-census";
        for elapsed in [WINDOW - tick, WINDOW, WINDOW + tick] {
            for success in [true, false] {
                clock.set(start + WINDOW - tick);
                let verdict = bounded(
                    Some(start),
                    reason,
                    || {
                        clock.set(start + elapsed);
                        if success {
                            Ok(())
                        } else {
                            Err(io::ErrorKind::WouldBlock.into())
                        }
                    },
                    || clock.get(),
                );
                if elapsed < WINDOW && success {
                    verdict.unwrap();
                } else if elapsed < WINDOW {
                    assert_eq!(verdict.unwrap_err().kind(), io::ErrorKind::WouldBlock);
                } else {
                    let error = verdict.unwrap_err();
                    assert_eq!(error.to_string(), reason);
                    assert!(!transient(&error));
                }
            }
        }
        assert!(
            bounded(
                Some(start),
                reason,
                || panic!("late walk"),
                || start + WINDOW
            )
            .is_err()
        );
        bounded(None, reason, || Ok(()), || panic!("no pause")).unwrap();
    }

    #[test]
    fn a_late_role_mismatch_keeps_its_original_veto() {
        let start = Instant::now();
        let clock = std::cell::Cell::new(start);
        let failure = bounded(
            Some(start),
            "browser-incomplete-live-census",
            || {
                clock.set(start + WINDOW);
                Err(io::Error::other("browser-critical-child-lost"))
            },
            || clock.get(),
        );
        assert_eq!(
            failure.unwrap_err().to_string(),
            "browser-critical-child-lost"
        );
    }

    #[test]
    fn paused_launch_is_due_on_the_next_poll_until_the_full_audit_clears_it() {
        let at = Instant::now();
        let tick = Duration::from_millis(15);
        assert!(!pending_audit(None, at + WINDOW, tick));
        assert!(!pending_audit(
            Some(at),
            at + tick - Duration::from_millis(1),
            tick
        ));
        for elapsed in [tick, tick * 2, WINDOW] {
            assert!(pending_audit(Some(at), at + elapsed, tick));
        }
        for reason in [
            "browser-process-parent-mismatch",
            "browser-process-leader-mismatch",
            "browser-critical-process-exit",
            "browser-unverified-process-exit",
        ] {
            assert!(!transient(&io::Error::other(reason)));
        }
    }

    #[test]
    fn renderer_exit_can_race_a_thread_sample_but_must_pass_the_entire_census() {
        let mut probes = 0;
        finish_paused(Instant::now(), || {
            probes += 1;
            match probes {
                1 => Err(io::ErrorKind::NotFound.into()),
                2 => Err(io::Error::from_raw_os_error(libc::ESRCH)),
                3 => Err(io::ErrorKind::WouldBlock.into()),
                _ => Ok(()),
            }
        })
        .unwrap();
        assert_eq!(probes, 4);
    }

    #[test]
    fn hard_failures_and_expired_pauses_never_restart_the_audit_window() {
        let mut probes = 0;
        let verdict = finish_paused(Instant::now(), || {
            probes += 1;
            Err(io::Error::other("browser-critical-child-lost"))
        });
        assert_eq!(probes, 1);
        assert_eq!(
            verdict.unwrap_err().to_string(),
            "browser-critical-child-lost"
        );
        let expired = Instant::now() - WINDOW;
        assert!(finish_paused(expired, || panic!("deadline reset")).is_err());
    }
}
