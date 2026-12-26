//! Protect history across the native callback queue without locking the actor
//! from an engine thread. Navigation itself remains independent of clearing.
use super::Inner;
use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(crate) struct HistoryClock(AtomicU64);

#[derive(Clone, Copy)]
pub(crate) struct Arrival {
    epoch: u64,
    pub received_at: u64,
}

impl HistoryClock {
    pub fn capture(&self) -> Arrival {
        Arrival {
            epoch: self.0.load(Ordering::Acquire),
            received_at: crate::browser::store::now_ms(),
        }
    }
}

#[derive(Default)]
pub(crate) struct HistoryClears {
    epoch: u64,
    recent: VecDeque<RangeInclusive<u64>>,
}

impl HistoryClears {
    pub fn permits(&self, arrival: Arrival) -> bool {
        // A reviewed interval ends at review time. Visits that arrived after
        // that cutoff but before confirmation must survive the delete.
        let intervening = self.epoch.saturating_sub(arrival.epoch);
        intervening <= self.recent.len() as u64
            && !self
                .recent
                .iter()
                .rev()
                .take(intervening as usize)
                .any(|range| range.contains(&arrival.received_at))
    }
}

impl Inner {
    /// Called under the actor lock only after the database deletion commits.
    pub(crate) fn history_cleared(&mut self, since: u64, until: u64) {
        let clears = &mut self.history_clears;
        // Bound memory even if an engine stalls. Older callbacks may still
        // update the page but cannot repopulate history without proof.
        if clears.recent.len() == 32 {
            clears.recent.pop_front();
        }
        clears.recent.push_back(since..=until);
        clears.epoch = self.history_clock.0.fetch_add(1, Ordering::Release) + 1;
        for tab in self.session.groups.iter_mut().flat_map(|g| &mut g.tabs) {
            tab.last_history_id = None;
            tab.last_history_url = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_cutoff_preserves_later_arrivals_and_checks_each_intervening_clear() {
        let mut inner = Inner::new("test".into());
        let early = Arrival {
            epoch: 0,
            received_at: 99,
        };
        let later = Arrival {
            epoch: 0,
            received_at: 101,
        };
        inner.history_cleared(50, 100);
        assert!(!inner.history_clears.permits(early));
        assert!(inner.history_clears.permits(later));
        inner.history_cleared(100, 101);
        assert!(!inner.history_clears.permits(early));
        assert!(!inner.history_clears.permits(later));
        assert!(inner.history_clears.permits(inner.history_clock.capture()));
    }
}
