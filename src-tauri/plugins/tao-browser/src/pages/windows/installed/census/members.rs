//! Validate JOBOBJECT_BASIC_PROCESS_ID_LIST before exposing any process IDs.
//! Only a renderer already pinned and signalled by the OS may enter the
//! departure path. An incomplete list can never authorize a frame or command.
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

pub(super) struct List {
    assigned: usize,
    ids: BTreeSet<u32>,
}

impl List {
    pub(super) fn decode(browser: u32, words: &[u64; 129], bytes: usize) -> Option<Self> {
        let assigned = words[0] as u32 as usize;
        let listed = (words[0] >> 32) as usize;
        if !(1..=128).contains(&assigned)
            || !(1..=128).contains(&listed)
            || bytes < (listed + 1) * size_of::<u64>()
            || bytes > size_of_val(words)
            || !bytes.is_multiple_of(size_of::<u64>())
            || words[listed + 1..].iter().any(|&id| id != 0)
        {
            return None;
        }
        let mut ids = BTreeSet::new();
        for &raw in &words[1..=listed] {
            let id = u32::try_from(raw).ok()?;
            if id == 0 || !ids.insert(id) {
                return None;
            }
        }
        ids.contains(&browser).then_some(Self { assigned, ids })
    }

    pub(super) fn complete(self) -> Option<BTreeSet<u32>> {
        (self.assigned == self.ids.len()).then_some(self.ids)
    }
}

pub(super) struct Departure<'a> {
    browser: u32,
    pid: u32,
    before: &'a BTreeSet<u32>,
    inconsistent: bool,
    confirmed_once: bool,
}

impl<'a> Departure<'a> {
    pub(super) fn new(browser: u32, pid: u32, before: &'a BTreeSet<u32>) -> Self {
        Self {
            browser,
            pid,
            before,
            inconsistent: false,
            confirmed_once: false,
        }
    }

    // Called once per poll of the existing 100 ms departure budget. A false
    // result only requests a fresh full audit, never acceptance of this list.
    pub(super) fn present<T>(
        &mut self,
        sample: List,
        accounting: impl FnOnce() -> io::Result<(u32, u32)>,
        observed: &BTreeMap<u32, u8>,
        held: &BTreeMap<u32, T>,
        lockdown: &BTreeMap<u32, T>,
    ) -> io::Result<bool> {
        let listed = sample.ids.len();
        let present = sample.ids.contains(&self.pid);
        let complete = sample.assigned == listed;
        if lockdown
            .keys()
            .any(|id| !sample.ids.contains(id) || observed.contains_key(id))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if complete && !self.inconsistent {
            return Ok(present);
        }

        // No other change can explain this count mismatch. Require that every
        // prior PID was pinned, including each still applying its token. A
        // previously unobserved transient child would change TotalProcesses.
        if self.pid == self.browser
            || observed.get(&self.pid) != Some(&b'r')
            || !held.contains_key(&self.pid)
            || !self.before.contains(&self.pid)
            || !sample.ids.contains(&self.browser)
            || !sample.ids.is_subset(self.before)
            || listed + usize::from(!present) != self.before.len()
            || self.before.iter().any(|id| {
                *id != self.browser
                    && !(observed.contains_key(id) && held.contains_key(id))
                    && !lockdown.contains_key(id)
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }

        if !complete {
            // The two count fields can straddle this renderer's removal.
            // Discard the list. Neither a second departure nor a reversal
            // after the first complete observation is a stable transition.
            let other_count = if present {
                self.before.len() - 1
            } else {
                self.before.len()
            };
            if self.confirmed_once || sample.assigned != other_count {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.inconsistent = true;
            return Ok(true);
        }
        if present {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let (active, total) = accounting()?;
        if active as usize != listed || total as usize != observed.len() + lockdown.len() + 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // Both complete reads must equal exactly the same original set
        // minus the signalled PID and agree with independent accounting.
        let wait = !self.confirmed_once;
        self.confirmed_once = true;
        Ok(wait)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::super::super::renderer_watch::departed;
    #[cfg(not(windows))]
    use super::super::departed;
    use super::*;
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };

    fn decode(assigned: u32, ids: &[u64], bytes: usize) -> Option<List> {
        let mut words = [0u64; 129];
        words[0] = u64::from(assigned) | (ids.len() as u64) << 32;
        for (slot, id) in words[1..].iter_mut().zip(ids) {
            *slot = *id;
        }
        List::decode(1, &words, bytes)
    }

    fn list(assigned: u32, ids: &[u64]) -> List {
        decode(assigned, ids, (ids.len() + 1) * 8).unwrap()
    }

    #[test]
    fn reject_short_overflow_empty_repeated_and_non_dword_job_ids() {
        for bytes in [0, 8, 16, 23, 25, 130 * 8] {
            assert!(decode(2, &[1, 2], bytes).is_none());
        }
        for ids in [&[1, 0], &[1, 1], &[2, 3], &[1, u32::MAX as u64 + 3]] {
            assert!(decode(2, ids, 24).is_none());
        }
        assert!(decode(1, &[], 8).is_none());
        assert!(decode(0, &[1], 16).is_none());
        assert!(decode(129, &[1], 16).is_none());
        let mut extra = [0u64; 129];
        extra[..3].copy_from_slice(&[(1 << 32) | 1, 1, 7]);
        assert!(List::decode(1, &extra, 24).is_none());
        let ids: Vec<_> = (1..=129).collect();
        assert!(decode(128, &ids, 129 * 8).is_none());
        assert_eq!(list(128, &ids[..128]).complete().unwrap().len(), 128);
        assert!(list(1, &[1, 2]).complete().is_none());
        assert!(list(3, &[1, 2]).complete().is_none());
        assert_eq!(list(2, &[2, 1]).complete().unwrap(), BTreeSet::from([1, 2]));
    }

    struct Census {
        observed: BTreeMap<u32, u8>,
        held: BTreeMap<u32, ()>,
        lockdown: BTreeMap<u32, ()>,
    }

    fn pinned() -> Census {
        // Browser 1, GPU 2, network 3, renderer 4, earlier retired renderer
        // 5, pinned renderer 6 in lockdown. TotalProcesses must still be 6.
        Census {
            observed: BTreeMap::from([(2, b'g'), (3, b'n'), (4, b'r'), (5, b'r')]),
            held: BTreeMap::from([(2, ()), (3, ()), (4, ()), (5, ())]),
            lockdown: BTreeMap::from([(6, ())]),
        }
    }

    impl Census {
        fn poll(
            &self,
            state: &mut Departure,
            sample: List,
            counts: (u32, u32),
        ) -> io::Result<bool> {
            state.present(
                sample,
                || Ok(counts),
                &self.observed,
                &self.held,
                &self.lockdown,
            )
        }
    }

    fn gap() -> List {
        list(5, &[1, 2, 3, 6])
    }

    fn full() -> List {
        list(4, &[1, 2, 3, 6])
    }

    #[test]
    fn only_a_signalled_renderer_can_explain_one_count_difference() {
        let before = BTreeSet::from([1, 2, 3, 4, 6]);
        let tree = pinned();
        for transient in [gap(), list(4, &[1, 2, 3, 4, 6])] {
            let mut state = Departure::new(1, 4, &before);
            assert!(tree.poll(&mut state, transient, (0, 0)).unwrap());
            assert!(tree.poll(&mut state, full(), (4, 6)).unwrap());
            assert!(
                !tree
                    .poll(&mut state, list(4, &[6, 3, 2, 1]), (4, 6))
                    .unwrap()
            );
        }
        for pid in [1, 2, 3, 5, 6, 7] {
            let mut state = Departure::new(1, pid, &before);
            assert!(tree.poll(&mut state, gap(), (4, 6)).is_err());
        }
        for sample in [
            list(6, &[1, 2, 3, 6]),
            list(5, &[1, 3, 6]),
            list(5, &[1, 2, 7, 6]),
            list(4, &[1, 2, 3, 4]),
        ] {
            let mut state = Departure::new(1, 4, &before);
            assert!(tree.poll(&mut state, sample, (4, 6)).is_err());
        }
        for id in [2, 3, 4] {
            let mut state = Departure::new(1, 4, &before);
            let mut missing = pinned();
            missing.held.remove(&id);
            assert!(missing.poll(&mut state, gap(), (4, 6)).is_err());
            let mut unknown = pinned();
            unknown.observed.remove(&id);
            assert!(unknown.poll(&mut state, gap(), (4, 6)).is_err());
        }
    }

    #[test]
    fn require_two_consecutive_identical_lists_and_accounting_witnesses() {
        let before = BTreeSet::from([1, 2, 3, 4, 6]);
        let tree = pinned();
        for second in [false, true] {
            let check = || {
                let mut state = Departure::new(1, 4, &before);
                assert!(tree.poll(&mut state, gap(), (0, 0)).unwrap());
                if second {
                    assert!(tree.poll(&mut state, full(), (4, 6)).unwrap());
                }
                state
            };
            for counters in [(3, 6), (5, 6), (4, 5), (4, 7)] {
                assert!(tree.poll(&mut check(), full(), counters).is_err());
            }
            for sample in [
                list(4, &[1, 2, 3, 7]),
                list(4, &[1, 2, 7, 6]),
                list(3, &[1, 2, 3]),
                list(5, &[1, 2, 3, 4, 6]),
            ] {
                assert!(tree.poll(&mut check(), sample, (4, 6)).is_err());
            }
            let mut state = check();
            assert!(
                state
                    .present(
                        full(),
                        || Err(io::ErrorKind::PermissionDenied.into()),
                        &tree.observed,
                        &tree.held,
                        &tree.lockdown
                    )
                    .is_err()
            );
            if second {
                assert!(tree.poll(&mut check(), gap(), (0, 0)).is_err());
            }
        }
    }

    #[test]
    fn two_confirmations_share_the_original_renderer_exit_budget() {
        let before = BTreeSet::from([1, 2, 3, 4, 6]);
        let tree = pinned();
        for (wait, persistent, expected) in
            [(94, false, true), (96, false, false), (0, true, false)]
        {
            let mut state = Departure::new(1, 4, &before);
            let start = Instant::now();
            let now = Cell::new(start);
            let advance = |d| now.set(now.get() + d);
            let mut reads = 0;
            let accepted = departed(
                Some(b'r'),
                |_| {
                    advance(Duration::from_millis(wait));
                    true
                },
                || {
                    reads += 1;
                    let sample = if persistent || reads == 1 {
                        gap()
                    } else {
                        full()
                    };
                    tree.poll(&mut state, sample, (4, 6))
                },
                || now.get(),
                advance,
            )
            .unwrap();
            assert_eq!(accepted, expected);
            assert!(reads <= 50 && now.get() - start <= Duration::from_millis(100));
        }
    }
}
