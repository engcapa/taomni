//! Prepare a new driver while it is still private; the first WK/GTK/Edge view
//! must never observe a route read before a later preference or vault change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    pub version: u64,
    pub vault_locked: bool,
}

/// No native operation is called while the caller holds its Core mutex.
/// The compare-and-publish closure performs only the final state update under
/// that mutex. A stale installation has no live views; retire it before retry.
pub(super) fn stage<S, O, E>(
    mut snapshot: impl FnMut() -> Result<(Stamp, S), E>,
    mut prepare: impl FnMut(Stamp, S) -> O,
    mut publish: impl FnMut(Stamp, O) -> Result<bool, E>,
    mut retire: impl FnMut() -> Result<(), E>,
    changed: impl FnOnce() -> E,
) -> Result<(), E> {
    for _ in 0..3 {
        let (stamp, source) = snapshot()?;
        let outcome = prepare(stamp, source);
        match publish(stamp, outcome) {
            Ok(true) => return Ok(()),
            Ok(false) => retire()?,
            Err(error) => {
                retire()?;
                return Err(error);
            }
        }
    }
    Err(changed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn initial() -> Stamp {
        Stamp {
            version: 1,
            vault_locked: false,
        }
    }

    #[test]
    fn an_old_direct_read_cannot_be_published_as_the_new_custom_route() {
        let current = Cell::new(initial());
        let visible = Cell::new(None);
        let stages = RefCell::new(Vec::new());
        let retires = Cell::new(0);
        let result = stage(
            || {
                let s = current.get();
                Ok((s, if s.version == 1 { "direct" } else { "custom" }))
            },
            |captured, route| {
                assert_eq!(visible.get(), None);
                stages.borrow_mut().push(route);
                if captured.version == 1 {
                    current.set(Stamp {
                        version: 2,
                        ..captured
                    });
                }
                route
            },
            |captured, route| {
                if current.get() != captured {
                    return Ok(false);
                }
                visible.set(Some(route));
                Ok(true)
            },
            || {
                retires.set(retires.get() + 1);
                Ok(())
            },
            || "changed",
        );
        assert_eq!(result, Ok(()));
        assert_eq!(&*stages.borrow(), &["direct", "custom"]);
        assert_eq!(retires.get(), 1);
        assert_eq!(visible.get(), Some("custom"));
    }

    #[test]
    fn vault_lock_between_private_preparation_and_publication_only_exposes_blocked() {
        let current = Cell::new(initial());
        let visible = Cell::new(None);
        stage(
            || Ok((current.get(), ())),
            |s, ()| {
                current.set(Stamp {
                    vault_locked: true,
                    ..s
                });
                !s.vault_locked
            },
            |s, permitted| {
                if s != current.get() {
                    return Ok(false);
                }
                visible.set(Some(permitted));
                Ok(true)
            },
            || Ok(()),
            || "changed",
        )
        .unwrap();
        assert_eq!(visible.get(), Some(false));
    }

    #[test]
    fn retirement_failure_churn_and_shutdown_cannot_publish_an_old_candidate() {
        for (publish, retire, out, n) in [
            (Ok(false), Err("retire"), "retire", 1),
            (Ok(false), Ok(()), "changed", 3),
            (Err("shutdown"), Ok(()), "shutdown", 1),
        ] {
            let retires = Cell::new(0);
            let result = stage(
                || Ok((initial(), ())),
                |_, ()| (),
                |_, ()| publish,
                || {
                    retires.set(retires.get() + 1);
                    retire
                },
                || "changed",
            );
            assert_eq!(result, Err(out));
            assert_eq!(retires.get(), n);
        }
    }
}
