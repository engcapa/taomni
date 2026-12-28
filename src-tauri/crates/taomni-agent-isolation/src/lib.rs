//! Paired isolation checks and a separately admitted offline Windows
//! ACP v2 transport. A probe never authorizes a subsequent process.
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(all(feature = "mac-helper", any(test, target_os = "macos")))]
mod wasi_text;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{check, child, text};

// The paired helper is deliberately versioned independently of user prompts.
pub const CHILD: &str = "--taomni-lpac-check-v1";
pub const EVIDENCE: &str = "windows.lpac.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub job: bool,
    pub restricted_token: bool,
    pub allowed_read: bool,
    pub denied_read: bool,
    pub denied_write: bool,
    pub denied_loopback: bool,
    pub cleaned: bool,
}

impl Evidence {
    pub const fn unverified() -> Self {
        Self {
            job: false,
            restricted_token: false,
            allowed_read: false,
            denied_read: false,
            denied_write: false,
            denied_loopback: false,
            cleaned: false,
        }
    }

    fn verified_controls(&self) -> bool {
        self.job
            && self.restricted_token
            && self.allowed_read
            && self.denied_read
            && self.denied_write
            && self.denied_loopback
    }

    pub fn complete(&self) -> bool {
        self.verified_controls() && self.cleaned
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
fn encode(allowed: bool, denied: bool, read_only: bool, blocked: bool) -> u8 {
    0x50 | allowed as u8 | (denied as u8) << 1 | (read_only as u8) << 2 | (blocked as u8) << 3
}

#[cfg(any(test, windows, target_os = "macos"))]
fn decode(code: u32, no_connection: bool) -> Option<Evidence> {
    (code & !0xf == 0x50).then_some(Evidence {
        job: true,
        restricted_token: true,
        allowed_read: code & 1 != 0,
        denied_read: code & 2 != 0,
        denied_write: code & 4 != 0,
        denied_loopback: no_connection && code & 8 != 0,
        cleaned: false,
    })
}

#[test]
fn r106_requires_each_separate_control_and_cleanup() {
    for bits in 0u8..16 {
        let code = encode(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
        for connected in [true, false] {
            let mut e = decode(code.into(), !connected).unwrap();
            assert!(!e.complete());
            e.cleaned = true;
            assert_eq!(e.complete(), bits == 15 && !connected);
            e.restricted_token = false;
            assert!(!e.complete());
        }
    }
    for invalid in [0, 1, 5, 0x15f, 254, u32::MAX] {
        assert!(decode(invalid, true).is_none());
    }
}
