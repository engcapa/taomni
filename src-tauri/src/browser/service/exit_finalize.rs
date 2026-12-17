//! Directed approval recheck and discard receipts. A receipt is unique to a
//! single window and delivery, including retries of the same exit operation.
use super::{BrowserService, EmitJob, ExitFinalizePhase, Inner};
use crate::browser::close_guard::{ExitStatusEvent, with_guards};
use crate::browser::session::{MAIN_WINDOW, new_id};
use std::sync::Arc;
use std::time::{Duration, Instant};

impl BrowserService {
    pub(crate) fn exit_leases(inner: &Inner) -> Vec<(String, String, u64)> {
        inner
            .session
            .leases
            .iter()
            .map(|l| (l.group_id.clone(), l.lease_id.clone(), l.epoch))
            .collect()
    }

    pub(crate) fn participates_in_exit(self: &Arc<Self>, window: &str, id: &str) -> bool {
        let inner = self.lock();
        inner
            .exit_finalize
            .as_ref()
            .is_some_and(|s| s.operation_id == id && s.windows.iter().any(|w| w == window))
            || with_guards(self, |store| {
                store
                    .exit_batches
                    .iter()
                    .any(|b| b.operation_id == id && b.window(window).is_some())
            })
    }

    fn send_exit_round(self: &Arc<Self>, checking: Option<&str>) -> Option<String> {
        let id = {
            let mut inner = self.lock();
            let leases = Self::exit_leases(&inner);
            let revision = inner.session.revision;
            let state = inner.exit_finalize.as_mut()?;
            if let Some(expected) = checking {
                if state.operation_id != expected
                    || state.leases != leases
                    || state.revision != revision
                    || state.phase == ExitFinalizePhase::Emitted
                {
                    return None;
                }
                state.phase = ExitFinalizePhase::Checking;
            } else {
                if state.phase == ExitFinalizePhase::Emitted {
                    return Some(state.operation_id.clone());
                }
                state.phase = ExitFinalizePhase::Emitted;
            }
            let id = state.operation_id.clone();
            let status = if checking.is_some() {
                "checking"
            } else {
                "finalized"
            };
            state.deadline = Some(Instant::now() + Duration::from_millis(2500));
            state.pending = state
                .windows
                .iter()
                .map(|w| (w.clone(), new_id("ack")))
                .collect();
            let pending = state.pending.clone();
            for (window, receipt) in pending {
                inner.outbox.push(EmitJob::ExitStatus {
                    window: window.clone(),
                    event: ExitStatusEvent {
                        operation_id: id.clone(),
                        window,
                        source_window: MAIN_WINDOW.to_string(),
                        status: status.into(),
                        reason: None,
                        receipt_id: Some(receipt),
                        remaining: Vec::new(),
                    },
                });
            }
            id
        };
        self.flush();
        Some(id)
    }

    /// Await each original renderer after backup and before any permanent
    /// shutdown. Missing windows, revoked approvals or stale leases fail closed.
    pub(crate) async fn recheck_exit(self: &Arc<Self>, id: &str) -> Result<(), String> {
        self.send_exit_round(Some(id)).ok_or("browser-exit-stale")?;
        loop {
            {
                let inner = self.lock();
                let state = inner.exit_finalize.as_ref().ok_or("browser-exit-stale")?;
                if state.operation_id != id
                    || state.phase != ExitFinalizePhase::Checking
                    || state.leases != Self::exit_leases(&inner)
                    || state.revision != inner.session.revision
                {
                    return Err("browser-exit-stale".into());
                }
                if state.pending.is_empty() {
                    return Ok(());
                }
                if state
                    .deadline
                    .is_none_or(|deadline| Instant::now() >= deadline)
                {
                    return Err("browser-exit-window-timeout".into());
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub(crate) fn request_exit_finalize(self: &Arc<Self>) -> Option<String> {
        self.send_exit_round(None)
    }

    pub(crate) fn ack_exit_finalize(&self, window: &str, id: &str, receipt: Option<&str>) -> bool {
        let mut inner = self.lock();
        let Some(state) = inner.exit_finalize.as_mut() else {
            return false;
        };
        if state.operation_id != id
            || state.phase == ExitFinalizePhase::Approved
            || state
                .deadline
                .is_none_or(|deadline| Instant::now() >= deadline)
            || receipt.is_none()
            || state.pending.get(window).map(String::as_str) != receipt
        {
            return false;
        }
        state.pending.remove(window);
        if state.phase == ExitFinalizePhase::Emitted && state.pending.is_empty() {
            inner.exit_finalize = None;
        }
        true
    }

    pub(crate) fn exit_finalize_pending_windows(&self, id: &str) -> Vec<String> {
        let inner = self.lock();
        let Some(state) = inner
            .exit_finalize
            .as_ref()
            .filter(|s| s.operation_id == id)
        else {
            return Vec::new();
        };
        let mut windows: Vec<_> = state.pending.keys().cloned().collect();
        windows.sort();
        windows
    }

    pub(crate) fn exit_finalize_pending(&self, id: &str) -> bool {
        self.lock().exit_finalize.as_ref().is_some_and(|s| {
            s.operation_id == id && s.phase == ExitFinalizePhase::Emitted && !s.pending.is_empty()
        })
    }
}
