//! Finite stage-only receipts. No offer ID, dialog title, path, identity,
//! filename, URL, error message or other event payload can be supplied.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy)]
pub(super) enum Stage {
    Received,
    OwnerVerified,
    PlatformRequested,
    NoPathReturned,
    PathReturned,
    OwnerRevalidated,
}

pub(super) struct Counts([AtomicU8; 6]);
impl Counts {
    pub(super) const fn new() -> Self {
        Self([const { AtomicU8::new(0) }; 6])
    }

    pub(super) fn observe(&self, qa_app: bool, stage: Stage) -> bool {
        qa_app
            && self.0[stage as usize]
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| {
                    (x < 8).then_some(x + 1)
                })
                .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_application_emits_nothing_and_does_not_consume_the_qa_budget() {
        let counts = Counts::new();
        for _ in 0..20 {
            assert!(!counts.observe(false, Stage::Received));
        }
        for _ in 0..8 {
            assert!(counts.observe(true, Stage::Received));
        }
        assert!(!counts.observe(true, Stage::Received));
    }

    #[test]
    fn opening_a_chooser_is_not_a_path_or_even_a_return_and_counts_do_not_wrap() {
        let counts = Counts::new();
        for stage in [
            Stage::Received,
            Stage::OwnerVerified,
            Stage::PlatformRequested,
            Stage::NoPathReturned,
            Stage::PathReturned,
            Stage::OwnerRevalidated,
        ] {
            for _ in 0..8 {
                assert!(counts.observe(true, stage));
            }
            for _ in 0..260 {
                assert!(!counts.observe(true, stage));
            }
        }
    }
}
