//! Commit the already-frozen actor guard only after the profile has unanimously agreed.
use super::*;

impl BrowserService {
    pub(crate) fn freeze_exit_batch(self: &Arc<Self>, operation: &str) -> Option<ExitBatch> {
        with_guards(self, |g| {
            g.exit_batches
                .iter()
                .find(|b| b.operation_id == operation)
                .cloned()
        })
    }
    pub(crate) fn seal_exit_batch(self: &Arc<Self>, inner: &mut Inner, batch: &ExitBatch) {
        inner.exit_finalize = Some(crate::browser::service::ExitFinalizeState {
            operation_id: batch.operation_id.clone(),
            windows: batch
                .windows
                .iter()
                .filter(|w| {
                    (w.window == MAIN_WINDOW && batch.main_receipt)
                        || (w.window != MAIN_WINDOW && w.has_lease && !w.tab_ids.is_empty())
                })
                .map(|window| window.window.clone())
                .collect(),
            pending: Default::default(),
            leases: batch.leases.clone(),
            revision: batch.revision,
            deadline: None,
            phase: crate::browser::service::ExitFinalizePhase::Approved,
        });
        with_guards(self, |store| {
            for window in &batch.windows {
                store
                    .close_guards
                    .retain(|guard| !(guard.exit_batch && guard.owner == window.window));
                store
                    .window_holds
                    .retain(|hold| hold.window != window.window);
            }
            store
                .exit_batches
                .retain(|candidate| candidate.operation_id != batch.operation_id);
        });
    }
}
