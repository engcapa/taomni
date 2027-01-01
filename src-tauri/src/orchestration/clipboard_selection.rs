//! Keep the Linux selection owner alive past the IPC response. Do not
//! keep a second text buffer, read the selection or reissue a failed write.
use std::sync::Mutex;

enum Lifecycle<T> {
    Idle,
    Serving(T),
    Closed,
}

pub(super) struct Selection<T>(Mutex<Lifecycle<T>>);

impl<T> Default for Selection<T> {
    fn default() -> Self {
        Self(Mutex::new(Lifecycle::Idle))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Unavailable,
    Write,
}

impl<T> Selection<T> {
    pub(super) fn publish(
        &self,
        open: impl FnOnce() -> Option<T>,
        set: impl FnOnce(&mut T) -> bool,
    ) -> Result<(), Failure> {
        // Never queue a previously authorized write behind a different user
        // decision or a shutdown. A later attempt needs a new request.
        let mut slot = self.0.try_lock().map_err(|_| Failure::Unavailable)?;
        match &mut *slot {
            Lifecycle::Closed => Err(Failure::Unavailable),
            Lifecycle::Idle => {
                let mut next = open().ok_or(Failure::Unavailable)?;
                if !set(&mut next) {
                    return Err(Failure::Write);
                }
                *slot = Lifecycle::Serving(next);
                Ok(())
            }
            Lifecycle::Serving(current) => {
                if set(current) {
                    Ok(())
                } else {
                    Err(Failure::Write)
                }
            }
        }
    }

    pub(super) fn close(&self) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let prior = std::mem::replace(&mut *slot, Lifecycle::Closed);
        drop(slot);
        drop(prior);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Lease<'a>(&'a Cell<u32>);

    impl Drop for Lease<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn r2426_a_success_keeps_the_owner_alive_until_final_shutdown() {
        let dropped = Cell::new(0);
        let owner = Selection::default();
        owner.publish(|| Some(Lease(&dropped)), |_| true).unwrap();
        assert_eq!(dropped.get(), 0);
        owner.publish(|| unreachable!(), |_| true).unwrap();
        assert_eq!(dropped.get(), 0);
        owner.close();
        owner.close();
        assert_eq!(dropped.get(), 1);
        assert_eq!(
            owner.publish(|| unreachable!(), |_| unreachable!()),
            Err(Failure::Unavailable)
        );
    }

    #[test]
    fn r2427_open_and_first_write_failure_do_not_install_a_handle_or_retry() {
        let dropped = Cell::new(0);
        let owner = Selection::default();
        assert_eq!(
            owner.publish(|| None, |_| unreachable!()),
            Err(Failure::Unavailable)
        );
        assert_eq!(
            owner.publish(|| Some(Lease(&dropped)), |_| false),
            Err(Failure::Write)
        );
        assert_eq!(dropped.get(), 1);
        owner.publish(|| Some(Lease(&dropped)), |_| true).unwrap();
        assert_eq!(dropped.get(), 1);
        drop(owner);
        assert_eq!(dropped.get(), 2);
    }

    #[test]
    fn r2428_a_failed_replacement_never_drops_the_existing_owner_or_reopens() {
        let dropped = Cell::new(0);
        let owner = Selection::default();
        owner.publish(|| Some(Lease(&dropped)), |_| true).unwrap();
        assert_eq!(
            owner.publish(|| unreachable!(), |_| false),
            Err(Failure::Write)
        );
        assert_eq!(dropped.get(), 0);
        owner.close();
        assert_eq!(dropped.get(), 1);
    }

    #[test]
    fn r2429_conflicting_publications_do_not_wait_or_run_later() {
        let owner = Selection::default();
        owner
            .publish(
                || Some(()),
                |_| {
                    assert_eq!(
                        owner.publish(|| unreachable!(), |_| unreachable!()),
                        Err(Failure::Unavailable)
                    );
                    true
                },
            )
            .unwrap();
        owner.close();
    }
}
