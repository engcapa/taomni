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
pub(super) const NO_DISPLAY: i32 = 45;
const NO_DISPLAY_MARKER: &[u8] = b"taomni-browser-sandbox-v1:no-display\n";
const RENDERED: &[u8] = b"taomni-browser-sandbox-v1:rendered\n";
const LIMITED: &[u8] = b"taomni-browser-sandbox-v1:limited\n";

pub(super) fn marker(code: i32) -> Option<&'static [u8]> {
    match code {
        0 => Some(RENDERED),
        FLAG_UNAVAILABLE => Some(LIMITED),
        NO_DISPLAY => Some(NO_DISPLAY_MARKER),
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

#[derive(Clone, Copy)]
pub(super) struct Assessment {
    pub qualification: Qualification,
    refusal: &'static str,
}

impl Assessment {
    pub const UNKNOWN: Self = Self {
        qualification: Qualification::Unverified,
        refusal: "sandbox-launch-unverified",
    };

    pub fn refusal(self) -> Option<&'static str> {
        (self.qualification == Qualification::Unverified).then_some(self.refusal)
    }

    pub fn from_receipts(status: ExitStatus, marker: &[u8], host_denied: bool) -> Self {
        // A diagnostic is negative evidence only. Conflicting positive and
        // negative reports cannot open either the protected or limited path.
        if host_denied {
            return Self {
                qualification: Qualification::Unverified,
                refusal: "sandbox-launch-host-denied",
            };
        }
        if status.code() == Some(NO_DISPLAY) && marker == NO_DISPLAY_MARKER {
            return Self {
                qualification: Qualification::Unverified,
                refusal: "sandbox-launch-display-unavailable",
            };
        }
        Self {
            qualification: Qualification::from_status(status, marker),
            ..Self::UNKNOWN
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    #[test]
    fn only_matching_negative_receipts_can_explain_but_never_authorize_startup() {
        let code = |n| ExitStatus::from_raw(n << 8);
        let display = Assessment::from_receipts(code(NO_DISPLAY), NO_DISPLAY_MARKER, false);
        assert_eq!(
            display.refusal(),
            Some("sandbox-launch-display-unavailable")
        );
        assert_eq!(display.qualification.observation(false), None);
        for (status, marker) in [
            (0, RENDERED),
            (FLAG_UNAVAILABLE, LIMITED),
            (INVALID, b"".as_slice()),
        ] {
            let denied = Assessment::from_receipts(code(status), marker, true);
            assert_eq!(denied.refusal(), Some("sandbox-launch-host-denied"));
            assert_eq!(denied.qualification.observation(true), None);
            assert_eq!(denied.qualification.observation(false), None);
        }
        assert_eq!(
            Assessment::from_receipts(code(0), NO_DISPLAY_MARKER, false).refusal(),
            Some("sandbox-launch-unverified")
        );
        assert_eq!(
            Assessment::from_receipts(code(NO_DISPLAY), LIMITED, false).refusal(),
            Some("sandbox-launch-unverified")
        );
        assert_eq!(
            Assessment::from_receipts(code(0), RENDERED, false).refusal(),
            None
        );
    }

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
