//! Keep TAP paused across a transient /proc race at the final F barrier.
//! This is the same census and deadline as during page creation. A missing
//! role, ownership mismatch or expired audit cannot become an orderly exit.
use std::{
    io, thread,
    time::{Duration, Instant},
};

pub(super) const WINDOW: Duration = Duration::from_millis(750);

pub(super) fn transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::WouldBlock
    ) || error.raw_os_error() == Some(libc::ESRCH)
}

pub(super) fn finish_paused(
    at: Instant,
    mut audit: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    loop {
        if at.elapsed() >= WINDOW {
            return Err(io::Error::other("browser-incomplete-shutdown-census"));
        }
        match audit() {
            Err(error) if transient(&error) => thread::sleep(Duration::from_millis(10)),
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
