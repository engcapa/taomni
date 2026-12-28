//! Keep the handle budget independent of the number of retired dispatches.
//! Recompute the first incomplete batch from the full sorted inventory on
//! every command. A cursor supplied by the caller could bypass earlier work.
pub(crate) const BATCH_SIZE: usize = 512;
pub(crate) const MAX_INVENTORY: usize = 16_384;
const MAX_EVIDENCE: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Batch {
    pub selected: usize,
    pub remaining: usize,
    total: usize,
    last: Option<String>,
}

impl Batch {
    pub fn observe(&mut self, name: &str, change: bool) -> Option<bool> {
        if self.total == MAX_INVENTORY
            || !valid_worker(name)
            || self
                .last
                .as_deref()
                .is_some_and(|previous| name <= previous)
        {
            return None;
        }
        self.last = Some(name.to_owned());
        self.total += 1;
        if !change {
            return Some(false);
        }
        if self.selected == BATCH_SIZE {
            self.remaining += 1;
            return Some(false);
        }
        self.selected += 1;
        Some(true)
    }

    pub fn include_root(&self) -> bool {
        self.remaining == 0
    }
}

pub(crate) fn valid_worker(s: &str) -> bool {
    s.strip_prefix("disp-").is_some_and(|suffix| {
        suffix.len() == 32
            && suffix
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

/// Encode unambiguous sections, including the evidence from skipped slots.
/// Previously confirmed bytes must never identify a different pending page.
pub(crate) fn append(buffer: &mut Vec<u8>, data: &[u8]) -> Option<std::ops::Range<usize>> {
    let start = buffer.len().checked_add(8)?;
    let end = start.checked_add(data.len())?;
    if end > MAX_EVIDENCE {
        return None;
    }
    buffer.extend_from_slice(&(data.len() as u64).to_le_bytes());
    buffer.extend_from_slice(data);
    Some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: usize) -> String {
        format!("disp-{n:032x}")
    }

    #[test]
    fn r145_progress_counts_only_changed_slots_and_root_waits_for_the_last_batch() {
        let mut changed = (0..1731).map(|n| n % 7 != 0).collect::<Vec<_>>();
        let total = changed.iter().filter(|v| **v).count();
        let mut protected = 0;
        for expected in [512, 512, total - 1024, 0] {
            let mut batch = Batch::default();
            for (index, pending) in changed.iter_mut().enumerate() {
                if batch.observe(&id(index), *pending).unwrap() {
                    assert!(*pending);
                    *pending = false;
                    protected += 1;
                }
            }
            assert_eq!(batch.selected, expected);
            assert_eq!(batch.remaining, total - protected);
            assert_eq!(batch.include_root(), protected == total);
        }
        assert!(changed.iter().all(|v| !v));
    }

    #[test]
    fn r145_an_invalid_or_oversized_inventory_cannot_end_a_batch_early() {
        let mut page = Batch::default();
        for i in 0..MAX_INVENTORY {
            assert_eq!(page.observe(&id(i), true), Some(i < BATCH_SIZE));
        }
        assert_eq!(page.observe(&id(MAX_INVENTORY), true), None);
        assert!(!page.include_root());
        let mut page = Batch::default();
        assert_eq!(page.observe(&id(1), false), Some(false));
        for name in [
            &id(0),
            &id(1),
            &id(14).to_uppercase(),
            &format!("{}/slot", id(2)),
            "new",
            "",
        ] {
            assert_eq!(page.observe(name, true), None);
        }
    }

    #[test]
    fn r145_skipped_evidence_is_length_bound_and_rejects_oversized_proofs() {
        let mut one = Vec::new();
        let first = append(&mut one, b"a").unwrap();
        let second = append(&mut one, b"bc").unwrap();
        assert_eq!(&one[first], b"a");
        assert_eq!(&one[second], b"bc");
        let mut other = Vec::new();
        append(&mut other, b"ab").unwrap();
        append(&mut other, b"c").unwrap();
        assert_ne!(one, other);
        let len = one.len();
        assert!(append(&mut one, &vec![0; MAX_EVIDENCE]).is_none());
        assert_eq!(one.len(), len);
    }
}
