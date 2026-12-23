//! A reported SDK preference is not proof that a sandbox child can launch.
use std::process::ExitStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Qualification {
    Launched,
    ExplicitlyUnavailable,
    Unverified,
}

pub(super) const FLAG_UNAVAILABLE: i32 = 43;
pub(super) const INVALID: i32 = 44;
const RENDERED: &[u8] = b"taomni-browser-sandbox-v1:rendered\n";
const LIMITED: &[u8] = b"taomni-browser-sandbox-v1:limited\n";

pub(super) fn marker(code: i32) -> Option<&'static [u8]> {
    match code {
        0 => Some(RENDERED),
        FLAG_UNAVAILABLE => Some(LIMITED),
        _ => None,
    }
}

impl Qualification {
    pub(super) fn from_status(status: ExitStatus, bytes: &[u8]) -> Self {
        match status.code() {
            Some(0) if bytes == RENDERED => Self::Launched,
            Some(FLAG_UNAVAILABLE) if bytes == LIMITED => Self::ExplicitlyUnavailable,
            _ => Self::Unverified,
        }
    }

    /// Only a genuine, consistently disabled SDK flag can enter the existing
    /// limited-owner review. A crash, timeout or contradictory report cannot.
    pub(crate) fn observation(self, enabled: bool) -> Option<bool> {
        match (self, enabled) {
            (Self::Launched, true) => Some(true),
            (Self::ExplicitlyUnavailable, false) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    #[test]
    fn successful_and_consistently_limited_are_separate() {
        assert_eq!(
            Qualification::from_status(ExitStatus::from_raw(0), RENDERED),
            Qualification::Launched
        );
        let limited =
            Qualification::from_status(ExitStatus::from_raw(FLAG_UNAVAILABLE << 8), LIMITED);
        assert_eq!(limited.observation(false), Some(false));
        assert_eq!(limited.observation(true), None);
        assert_eq!(Qualification::Launched.observation(true), Some(true));
        assert_eq!(Qualification::Launched.observation(false), None);
    }
    #[test]
    fn executable_exit_without_the_matching_renderer_receipt_is_unverified() {
        for (code, bytes) in [
            (0, LIMITED),
            (0, b"".as_slice()),
            (FLAG_UNAVAILABLE, RENDERED),
            (44, LIMITED),
        ] {
            assert_eq!(
                Qualification::from_status(ExitStatus::from_raw(code << 8), bytes),
                Qualification::Unverified
            );
        }
        assert_eq!(marker(0), Some(RENDERED));
        assert_eq!(marker(FLAG_UNAVAILABLE), Some(LIMITED));
        assert_eq!(marker(INVALID), None);
    }
    #[test]
    fn signals_and_other_failures_never_become_an_approvable_state() {
        for raw in [5, 6, 9, 11, 1 << 8, INVALID << 8, 127 << 8] {
            let q = Qualification::from_status(ExitStatus::from_raw(raw), RENDERED);
            assert_eq!(q, Qualification::Unverified);
            assert_eq!(q.observation(false), None);
            assert_eq!(q.observation(true), None);
        }
    }
}
