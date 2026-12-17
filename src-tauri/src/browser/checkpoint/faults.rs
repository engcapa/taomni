//! Test-only, thread-local failure injection for checkpoint transaction phases.
//!
//! Every unit test runs on its own thread, so arming a fault here cannot leak
//! into a concurrently running test. The module only exists in test builds.

use std::cell::RefCell;

use super::super::model::BrowserError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaultPoint {
    StartupWritePending,
    StartupDeletePending,
    StartupDeleteWorking,
    StartupCommit,
    RestoreWriteWorking,
    RestoreDeletePending,
    RestoreCommit,
    SaveWritePending,
    SaveWriteWorking,
    SaveCommit,
    DiscardDeletePending,
    DiscardCommit,
}

thread_local! {
    static ARMED: RefCell<Option<FaultPoint>> = const { RefCell::new(None) };
}

/// Arm one failure at `point` for the current test thread.
pub(crate) fn fail_next(point: FaultPoint) {
    ARMED.with(|slot| *slot.borrow_mut() = Some(point));
}

/// Disarm any pending failure on the current test thread.
pub(crate) fn clear() {
    ARMED.with(|slot| *slot.borrow_mut() = None);
}

fn take(point: FaultPoint) -> bool {
    ARMED.with(|slot| {
        let mut slot = slot.borrow_mut();
        if *slot == Some(point) {
            *slot = None;
            true
        } else {
            false
        }
    })
}

/// Return a storage error when the armed fault matches `point`. The
/// surrounding SQLite transaction drops and rolls back as for any real error.
pub(crate) fn maybe_fail(point: FaultPoint, detail: &str) -> Result<(), BrowserError> {
    if take(point) {
        return Err(BrowserError::storage(detail));
    }
    Ok(())
}
