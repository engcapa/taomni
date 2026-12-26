//! Per-physical-view evidence for a Core Back/Forward action. An engine history item
//! is eligible only after this physical view committed its exact GET. Never
//! treat a page-supplied URL, a gesture, or a redirect as a Core selection.
use std::collections::VecDeque;

pub(super) struct History<T> {
    committed: VecDeque<(T, String)>,
    selection: Option<(u64, String, String)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            committed: VecDeque::new(),
            selection: None,
        }
    }
}

impl<T: Eq> History<T> {
    pub(super) fn clear_selection(&mut self) {
        self.selection = None;
    }

    pub(super) fn commit(&mut self, item: T, url: &str, method: Option<&str>) {
        self.clear_selection();
        self.committed.retain(|(old, _)| old != &item);
        if method == Some("GET") {
            self.committed.push_front((item, url.to_owned()));
            self.committed.truncate(32);
        }
    }

    pub(super) fn select(&mut self, epoch: u64, from: (&T, &str), to: (&T, &str)) {
        self.clear_selection();
        let recorded =
            |(item, uri): (&T, &str)| self.committed.iter().any(|(i, u)| i == item && u == uri);
        if from.0 != to.0 && recorded(from) && recorded(to) {
            self.selection = Some((epoch, from.1.to_owned(), to.1.to_owned()));
        }
    }

    pub(super) fn take_source(
        &mut self,
        epoch: u64,
        url: &str,
        history_get: bool,
    ) -> Option<String> {
        let (selected_epoch, source, target) = self.selection.take()?;
        (history_get && epoch == selected_epoch && url == target).then_some(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "http://localhost:9100/a";
    const B: &str = "http://localhost:9100/b";

    fn pair() -> History<u8> {
        let mut h = History::default();
        h.commit(1, A, Some("GET"));
        h.commit(2, B, Some("GET"));
        h.select(5, (&2, B), (&1, A));
        h
    }

    #[test]
    fn original_pair_can_be_consumed_once_in_either_direction() {
        let mut h = pair();
        assert_eq!(h.take_source(5, A, true).as_deref(), Some(B));
        assert_eq!(h.take_source(5, A, true), None);
        h.select(5, (&1, A), (&2, B));
        assert_eq!(h.take_source(5, B, true).as_deref(), Some(A));
    }

    #[test]
    fn mismatch_consumes_the_selection_and_cannot_be_replayed() {
        for (epoch, url, history) in [(4, A, true), (5, B, true), (5, A, false)] {
            let mut h = pair();
            assert_eq!(h.take_source(epoch, url, history), None);
            assert_eq!(h.take_source(5, A, true), None);
        }
    }

    #[test]
    fn another_item_with_the_same_url_and_uncommitted_edits_do_not_qualify() {
        for (from, to) in [((&2, B), (&3, A)), ((&3, B), (&1, A)), ((&2, A), (&1, A))] {
            let mut h = pair();
            h.select(5, from, to);
            assert_eq!(h.take_source(5, A, true), None);
        }
        for method in [Some("POST"), None] {
            let mut h = pair();
            h.commit(1, A, method);
            h.select(5, (&2, B), (&1, A));
            assert_eq!(h.take_source(5, A, true), None);
        }
    }

    #[test]
    fn stop_commit_or_eviction_disarms_the_old_selection() {
        let mut h = pair();
        h.clear_selection();
        assert_eq!(h.take_source(5, A, true), None);
        for n in 3..=35 {
            h.commit(n, B, Some("GET"));
        }
        assert_eq!(h.committed.len(), 32);
        h.select(5, (&35, B), (&1, A));
        assert_eq!(h.take_source(5, A, true), None);
    }
}
