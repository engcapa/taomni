//! App-exit batch state/event types (review S03; extracted from close_guard.rs).

use serde::Serialize;

/// Per-window state inside an app-exit batch (review S03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitWindowStatus {
    Pending,
    Approved,
    Cancelled,
    Failed,
}

impl ExitWindowStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExitWindow {
    pub window: String,
    pub group_id: String,
    pub has_lease: bool,
    pub tab_ids: Vec<String>,
    pub status: ExitWindowStatus,
    pub guard_operation_id: Option<String>,
    pub reason: Option<String>,
}

/// One app-exit preflight covering the main window, every detached window and
/// hidden groups. Original windows resolve their local documents; Core probes
/// native pages and verifies every window before the exit may commit.
#[derive(Debug, Clone)]
pub(crate) struct ExitBatch {
    /// Main window's frozen close guard operation id, or a synthetic batch id
    /// when the main window has no browser group.
    pub operation_id: String,
    /// Session revision frozen at prepare; any session mutation invalidates
    /// the whole exit batch (all windows must agree to the same state).
    pub revision: u64,
    pub created_at: u64,
    pub windows: Vec<ExitWindow>,
    pub leases: Vec<(String, String, u64)>,
    /// Only the physical owner sends a receipt to the main renderer.
    pub main_receipt: bool,
}

impl ExitBatch {
    pub(crate) fn pending_windows(&self) -> Vec<String> {
        self.windows
            .iter()
            .filter(|window| window.status == ExitWindowStatus::Pending)
            .map(|window| window.window.clone())
            .collect()
    }

    pub(crate) fn window(&self, label: &str) -> Option<&ExitWindow> {
        self.windows.iter().find(|window| window.window == label)
    }

    pub(crate) fn window_mut(&mut self, label: &str) -> Option<&mut ExitWindow> {
        self.windows
            .iter_mut()
            .find(|window| window.window == label)
    }
}

/// Directed event asking a detached window to run its exit preflight.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExitRequestEvent {
    pub operation_id: String,
    pub window: String,
    pub group_id: String,
    pub intent: String,
}

/// Directed event reporting an exit batch transition to participating windows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExitStatusEvent {
    pub operation_id: String,
    pub window: String,
    /// Window whose action caused the status (or "main" for batch-level abort).
    pub source_window: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Windows still pending at the time of the event.
    pub remaining: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
}
