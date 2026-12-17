//! Finalized browser-discard acknowledgement after the last fallible exit step.

use super::*;
use crate::browser::close_guard::ExitStatusEvent;
use crate::browser::service::{BrowserService, EmitJob, ExitFinalizePhase};
use crate::browser::session::MAIN_WINDOW;
use std::sync::Arc;

impl BrowserService {
    /// Emit the finalized status after the last fallible exit step succeeded.
    /// Selecting the batch/windows and entering the awaiting-ACK phase happen
    /// under one lock so an ACK can never race ahead of the emitted event.
    pub(crate) fn request_exit_finalize(self: &Arc<Self>) -> Option<String> {
        let operation_id = {
            let mut inner = self.lock();
            let Some(state) = inner.exit_finalize.as_mut() else {
                return None;
            };
            if state.phase != ExitFinalizePhase::Approved {
                return Some(state.operation_id.clone());
            }
            let windows = state.windows.clone();
            let op_id = state.operation_id.clone();
            state.pending = windows.iter().cloned().collect();
            state.phase = ExitFinalizePhase::Emitted;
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
            op_id
        };
        self.flush();
        Some(operation_id)
    }

    /// Record one window's confirmation that finalized discards were applied.
    /// Only the first ACK from an actually addressed window in the emitted
    /// phase is accepted.
    pub(crate) fn ack_exit_finalize(&self, window: &str, operation_id: &str) -> bool {
        let mut inner = self.lock();
        let Some(state) = inner.exit_finalize.as_mut() else {
            return false;
        };
        if state.operation_id != operation_id || state.phase != ExitFinalizePhase::Emitted {
            return false;
        }
        if !state.windows.iter().any(|entry| entry == window) {
            return false;
        }
        let removed = state.pending.remove(window);
        if removed && state.pending.is_empty() {
            inner.exit_finalize = None;
        }
        removed
    }

    /// Pending window labels for bounded timeout diagnostics (never address or
    /// document contents).
    pub(crate) fn exit_finalize_pending_windows(&self, operation_id: &str) -> Vec<String> {
        let inner = self.lock();
        inner
            .exit_finalize
            .as_ref()
            .filter(|state| state.operation_id == operation_id)
            .map(|state| {
                let mut windows: Vec<String> = state.pending.iter().cloned().collect();
                windows.sort();
                windows
            })
            .unwrap_or_default()
    }

    pub(crate) fn exit_finalize_pending(&self, operation_id: &str) -> bool {
        let inner = self.lock();
        inner.exit_finalize.as_ref().is_some_and(|state| {
            state.operation_id == operation_id
                && state.phase == ExitFinalizePhase::Emitted
                && !state.pending.is_empty()
        })
    }
}
