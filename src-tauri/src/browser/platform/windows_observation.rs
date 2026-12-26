//! Bounded passive counters, per original native view in the isolated QA app.
//! They report only fixed event names and small ordinals, never request data.

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug)]
pub(super) enum Stage {
    TopLevelCallback,
    ResourceDenialApplied,
    OriginalDownloadSuppressedOnEntry,
    OriginalDownloadOffered,
    ResourceDenialNotInstalled,
}

#[derive(Clone, Default)]
pub(super) struct Observations(Option<Arc<[AtomicU8; 5]>>);

impl Observations {
    pub(super) fn for_qa(enabled: bool) -> Self {
        Self(enabled.then(|| Arc::new(Default::default())))
    }
    pub(super) fn next(&self, stage: Stage) -> Option<u8> {
        let count = &self.0.as_ref()?[stage as usize];
        let mut seen = count.load(Ordering::Relaxed);
        while seen < 8 {
            match count.compare_exchange_weak(seen, seen + 1, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return Some(seen + 1),
                Err(current) => seen = current,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_hosts_never_produce_observations() {
        let counters = Observations::for_qa(false);
        assert!(counters.0.is_none());
        for stage in [
            Stage::TopLevelCallback,
            Stage::ResourceDenialApplied,
            Stage::OriginalDownloadSuppressedOnEntry,
            Stage::OriginalDownloadOffered,
            Stage::ResourceDenialNotInstalled,
        ] {
            assert_eq!(counters.next(stage), None);
        }
    }
    #[test]
    fn navigation_download_and_resource_callbacks_on_one_view_keep_independent_budgets() {
        let installed = Observations::for_qa(true);
        let navigation = installed.clone();
        let download = installed.clone();
        let resource = installed.clone();
        for ordinal in 1..=8 {
            assert_eq!(resource.next(Stage::ResourceDenialApplied), Some(ordinal));
        }
        assert_eq!(installed.next(Stage::ResourceDenialApplied), None);
        assert_eq!(navigation.next(Stage::TopLevelCallback), Some(1));
        assert_eq!(download.next(Stage::OriginalDownloadOffered), Some(1));
        assert_eq!(resource.next(Stage::ResourceDenialNotInstalled), Some(1));
        assert_eq!(installed.next(Stage::TopLevelCallback), Some(2));
        assert_eq!(installed.next(Stage::OriginalDownloadOffered), Some(2));
    }

    #[test]
    fn per_stage_and_per_view_counts_never_wrap_and_accept_no_event_payload() {
        let owner = Observations::for_qa(true);
        let callback = owner.clone();
        for i in 1..=8 {
            assert_eq!(callback.next(Stage::TopLevelCallback), Some(i));
        }
        for _ in 0..255 {
            assert_eq!(owner.next(Stage::TopLevelCallback), None);
        }
        assert_eq!(
            owner.next(Stage::OriginalDownloadSuppressedOnEntry),
            Some(1)
        );
        assert_eq!(owner.next(Stage::OriginalDownloadOffered), Some(1));
        assert_eq!(owner.next(Stage::ResourceDenialApplied), Some(1));
        assert_eq!(
            Observations::for_qa(true).next(Stage::TopLevelCallback),
            Some(1)
        );
    }
}
