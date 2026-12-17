//! Finalized browser-discard acknowledgement after the last fallible exit step.

use super::*;
use crate::browser::close_guard::ExitStatusEvent;
use crate::browser::service::{BrowserService, EmitJob};
use crate::browser::session::MAIN_WINDOW;
use std::sync::Arc;

impl BrowserService {
    /// Emit the finalized status after the last fallible exit step succeeded.
    pub(crate) fn request_exit_finalize(self: &Arc<Self>) -> Option<String> {
        let (operation_id, windows) = {
            let inner = self.lock();
            let state = inner.exit_finalize.as_ref()?;
            (
                state.operation_id.clone(),
                state.pending.iter().cloned().collect::<Vec<_>>(),
            )
        };
        {
            let mut inner = self.lock();
            let op_id = inner
                .exit_finalize
                .as_ref()
                .map(|state| state.operation_id.clone());
            if let Some(op_id) = op_id {
                for window in &windows {
                    inner.outbox.push(EmitJob::ExitStatus {
                        window: window.clone(),
                        event: ExitStatusEvent {
                            operation_id: op_id.clone(),
                            window: window.clone(),
                            source_window: MAIN_WINDOW.to_string(),
                            status: "finalized".to_string(),
                            reason: None,
                            remaining: Vec::new(),
                        },
                    });
                }
            }
        }
        self.flush();
        Some(operation_id)
    }

    /// Record one window's confirmation that finalized discards were applied.
    pub(crate) fn ack_exit_finalize(&self, window: &str, operation_id: &str) -> bool {
        let mut inner = self.lock();
        let Some(state) = inner.exit_finalize.as_mut() else {
            return false;
        };
        if state.operation_id != operation_id {
            return false;
        }
        state.pending.remove(window);
        if state.pending.is_empty() {
            inner.exit_finalize = None;
        }
        true
    }

    pub(crate) fn exit_finalize_pending(&self, operation_id: &str) -> bool {
        let inner = self.lock();
        inner
            .exit_finalize
            .as_ref()
            .is_some_and(|state| state.operation_id == operation_id && !state.pending.is_empty())
    }
}
