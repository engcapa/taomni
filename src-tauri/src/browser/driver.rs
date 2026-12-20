//! Native web-view driver for the built-in browser (design §§4, 6, 7).
//!
//! The public interface in this file is the frozen contract shared with the
//! Core browser service (`browser::session`). Platform specifics — WebKitGTK
//! on Linux, a limited-capability stub on other targets, the local proxy
//! forwarder and the keyboard adapter — live under `browser::platform`.
//!
//! Isolation invariants (see `platform::linux`):
//! - Remote pages are hosted by native `webkit2gtk::WebView` instances created
//!   with an independent `WebsiteDataManager` / `WebContext` /
//!   `UserContentManager`, never by Wry/Tauri and never with a script message
//!   handler, host bridge, initialization script or application protocol.
//! - Every top-level navigation, new-window request, permission request and
//!   download is admitted by the driver itself; the Core service re-validates
//!   user input, but a compromised renderer or a page-initiated redirect must
//!   never rely on Core oversight alone.
//! - `Driver::new` touches neither WebKit nor the filesystem. Site data
//!   directories and the GTK overlay are created lazily on the first view, and
//!   only after `attach` has supplied an `AppHandle`.
//!
//! The driver never logs URLs, query strings or proxy credentials.

use crate::browser::model::{
    BrowserError, BrowserRect, Caps, DownloadTransport, EngineDownloadStatus, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use crate::browser::platform::PlatformDriver;
use crate::browser::policy;
use crate::runtime::paths::ProfilePaths;
use std::sync::Arc;
use tauri::AppHandle;

/// Specification for one browser page view.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewSpec {
    pub tab_id: String,
    pub window_label: String,
    /// Empty means "create the view without loading anything yet"; a non-empty
    /// URL is re-validated and loaded before `ensure_view` returns.
    pub url: String,
    /// Zoom factor in the 0.5–2.0 range (clamped by the driver).
    pub zoom: f64,
}

/// A web tab whose page reported an active `beforeunload`/leave guard during
/// a non-destructive probe. `source` is a sanitized scheme+host origin only
/// (never path, query, userinfo or credentials).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaveProtection {
    pub tab_id: String,
    pub source: String,
}

/// Explicit tri-state result of a non-destructive leave probe (review S02).
///
/// `Allowed` means every queried loaded page was verified and none blocks.
/// `NeedsConfirm` lists pages that reported an active leave guard.
/// `Unknown` lists loaded pages whose guard state could not be verified
/// (unsupported platform, timeout, missing/replaced view or navigation during
/// the probe). Callers must treat unknown pages conservatively as requiring an
/// explicit impact confirmation, never as allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaveProbeOutcome {
    Allowed,
    NeedsConfirm(Vec<LeaveProtection>),
    Unknown { tab_ids: Vec<String> },
}

/// Events emitted to Core. Windows passes only an opaque handle to pending
/// popup navigation. The engine owns all request data and the opener link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverEvent {
    #[cfg(windows)]
    Popup {
        tab_id: String,
        request: String,
        origin: String,
        gesture: bool,
        protocol: Option<String>,
    },
    #[cfg(windows)]
    PopupClosed {
        opener: String,
        tab_id: String,
    },
    LoadStarted {
        tab_id: String,
        url: String,
        is_main_frame: bool,
        method: Option<String>,
        user_gesture: bool,
        is_redirect: bool,
    },
    LoadCommitted {
        tab_id: String,
        url: String,
    },
    LoadFinished {
        tab_id: String,
        url: String,
    },
    /// The engine reported a non-blank top-level document whose URL cannot
    /// be validated. Do not send the untrusted URI (it may contain secrets).
    DocumentRejected {
        tab_id: String,
    },
    LoadFailed {
        tab_id: String,
        url: String,
        is_main_frame: bool,
        error: BrowserError,
    },
    TitleChanged {
        tab_id: String,
        title: String,
    },
    UriChanged {
        tab_id: String,
        url: String,
        is_main_frame: bool,
    },
    HistoryChanged {
        tab_id: String,
        can_go_back: bool,
        can_go_forward: bool,
    },
    NewWindowRequest {
        tab_id: String,
        url: String,
        method: String,
        user_gesture: bool,
        opener: bool,
    },
    ExternalProtocol {
        tab_id: String,
        scheme: String,
    },
    PermissionDenied {
        tab_id: String,
        kind: String,
    },
    DownloadRequested {
        tab_id: String,
        url: String,
        method: String,
        suggested_name: String,
        size: Option<u64>,
        mime: Option<String>,
        etag: Option<String>,
        last_modified: Option<String>,
        digest_sha256: Option<String>,
        transport: DownloadTransport,
        /// Response URI after native redirects (None when unavailable).
        final_url: Option<String>,
        /// Native response status code when available.
        status: Option<u16>,
        /// Opaque transfer id; Some iff `transport == EngineManaged`.
        engine_transfer_id: Option<String>,
    },
    /// Interception-time rejection before any offer/task exists (R08).
    /// `reason` is a stable detail id such as `auth-required`, `login-page`,
    /// `engine-unavailable` or `unsupported-response`.
    DownloadRejected {
        tab_id: String,
        url: String,
        reason: String,
    },
    NewWindowBlocked {
        tab_id: String,
        url: String,
        reason: String,
    },
    FindResult {
        tab_id: String,
        query: String,
        matches: i32,
        current: i32,
        failed: bool,
    },
    Command {
        tab_id: String,
        command: String,
    },
    /// The page's web process crashed or exceeded its memory limit. Core maps
    /// this to `phase = crashed` / `ENGINE_CRASHED`; a retry rebuilds the view
    /// through `destroy_view` + `ensure_view` (or `ensure_view` directly, which
    /// replaces a crashed view).
    ProcessTerminated {
        tab_id: String,
    },
}

/// Thread-safe event sink supplied by Core.
pub type DriverSink = Arc<dyn Fn(DriverEvent) + Send + Sync>;

/// Native view driver. `Driver` is `Send + Sync`; all GTK/WebKit work is
/// marshalled to the main thread internally.
pub struct Driver {
    inner: PlatformDriver,
}

impl Driver {
    #[cfg(windows)]
    pub(crate) fn answer_popup(
        &self,
        request: String,
        source: String,
        spec: ViewSpec,
        allow: bool,
    ) -> Result<Option<String>, BrowserError> {
        self.inner.answer_popup(request, source, spec, allow)
    }

    /// Create a driver for one application profile. Does not touch WebKit, the
    /// display server or the filesystem; the profile's site directory is
    /// created on the first view.
    pub fn new(paths: ProfilePaths) -> Self {
        Self {
            inner: PlatformDriver::new(paths),
        }
    }

    /// Platform capabilities and limitations. Safe to call before `attach`.
    pub fn caps(&self) -> Caps {
        self.inner.caps()
    }

    /// Attach the Tauri app handle and Core event sink. May be called from any
    /// thread; no WebKit or GTK work happens here.
    pub fn attach(&self, app: AppHandle, sink: DriverSink) {
        self.inner.attach(app, sink)
    }

    /// Apply the resolved egress route. Direct routes force WebKit's explicit
    /// `NoProxy` mode; explicit routes start a loopback-only forwarder and
    /// switch WebKit to `Custom` proxy. Never silently falls back to direct
    /// when an explicit route fails. Existing views are not reloaded by the
    /// driver; Core decides when to navigate or reload.
    pub fn set_proxy(&self, route: ResolvedEgress) -> Result<(), BrowserError> {
        self.inner.set_proxy(route)
    }

    /// Fail closed: immediately stop all network egress from existing and
    /// future native views until a subsequent successful `set_proxy`. Linux
    /// points WebKit at a loopback sink, drops the old forwarder (closing
    /// tunnels), stops every view and terminates its web process. Returns an
    /// error if the block could not be confirmed; callers still treat the
    /// network gate as closed.
    pub fn block_network(&self) -> Result<(), BrowserError> {
        self.inner.block_network()
    }

    /// Current state/bytes of an engine-managed download transfer (R08).
    /// Unknown ids report `EngineDownloadState::Unknown`.
    pub fn engine_download_status(
        &self,
        transfer_id: &str,
    ) -> Result<EngineDownloadStatus, BrowserError> {
        self.inner.engine_download_status(transfer_id)
    }

    /// Abort an engine-managed download transfer; idempotent for unknown ids.
    pub fn cancel_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        self.inner.cancel_engine_download(transfer_id)
    }

    /// Non-destructively ask each listed native view whether leaving would be
    /// blocked by a `beforeunload`/unsaved-form guard. MUST NOT close,
    /// destroy, navigate, reload or hide any view. Tabs without a native view
    /// are skipped. Platforms that cannot probe return `UNAVAILABLE` with
    /// detail `leave-probe-unsupported`; Core then reports
    /// `platformLeaveSupported=false`.
    pub fn probe_leave(&self, tab_ids: &[String]) -> Result<Vec<LeaveProtection>, BrowserError> {
        match self.inner.probe_leave_outcome(tab_ids)? {
            LeaveProbeOutcome::Allowed => Ok(Vec::new()),
            LeaveProbeOutcome::NeedsConfirm(items) => Ok(items),
            LeaveProbeOutcome::Unknown { .. } => {
                Err(BrowserError::new(ErrorCode::Unavailable, false).detail("leave-probe-unknown"))
            }
        }
    }

    /// Tri-state non-destructive leave probe (review S02). Guarantees that a
    /// page whose guard state could not be verified is reported as `Unknown`
    /// instead of an empty "allowed" list.
    pub fn probe_leave_outcome(
        &self,
        tab_ids: &[String],
    ) -> Result<LeaveProbeOutcome, BrowserError> {
        self.inner.probe_leave_outcome(tab_ids)
    }

    /// Native views actually held by the driver for the given tab ids. Used
    /// by R05 to distinguish expected no-view tabs from a missing view before
    /// `move_views`. Platforms that cannot answer return `UNAVAILABLE` with
    /// detail `held-views-unsupported`.
    pub fn held_views(&self, tab_ids: &[String]) -> Result<Vec<String>, BrowserError> {
        self.inner.held_views(tab_ids)
    }

    /// Create (or ensure) the native view for a tab in its owning window and
    /// load `spec.url` when non-empty. The view starts hidden; Core calls
    /// `show_tab` once the window layout is known.
    pub fn ensure_view(&self, app: &AppHandle, spec: ViewSpec) -> Result<(), BrowserError> {
        if !spec.url.trim().is_empty() {
            // Defense in depth: Core validates user input, and the driver
            // re-validates every URL it is asked to load.
            let parsed = policy::validate_web_url(&spec.url)?;
            if policy::is_reserved_address(&parsed) {
                return Err(BrowserError::policy_denied("reserved-address"));
            }
        }
        self.inner.ensure_view(app, spec)
    }

    /// Navigate an existing tab after re-validating the target URL.
    pub fn navigate(&self, tab_id: &str, url: &str) -> Result<(), BrowserError> {
        let parsed = policy::validate_web_url(url)?;
        if policy::is_reserved_address(&parsed) {
            return Err(BrowserError::policy_denied("reserved-address"));
        }
        self.inner.navigate(tab_id, parsed.as_str())
    }

    pub fn back(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.inner.back(tab_id)
    }

    pub fn forward(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.inner.forward(tab_id)
    }

    pub fn reload(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.inner.reload(tab_id)
    }

    pub fn stop(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.inner.stop(tab_id)
    }

    pub fn set_zoom(&self, tab_id: &str, zoom: f64) -> Result<(), BrowserError> {
        self.inner.set_zoom(tab_id, zoom)
    }

    /// Start a new find query or advance to the next (`forward = true`) or
    /// previous match of the current query.
    pub fn find(&self, tab_id: &str, text: &str, forward: bool) -> Result<(), BrowserError> {
        self.inner.find(tab_id, text, forward)
    }

    /// Finish the find session, remove highlights and emit a cleared result.
    pub fn clear_find(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.inner.clear_find(tab_id)
    }

    /// Focus the tab's page view, or the trusted shell webview when `tab_id` is
    /// `None` (so keyboard input returns to the address bar/toolbar).
    pub fn focus(&self, window_label: &str, tab_id: Option<&str>) -> Result<(), BrowserError> {
        self.inner.focus(window_label, tab_id)
    }

    /// Store and apply the visible page rectangle (shell CSS/logical pixels)
    /// for a browser window. Invisible, empty, minimized or unmapped windows
    /// hide all their views.
    pub fn set_window_layout(
        &self,
        window_label: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        self.inner.set_window_layout(window_label, rect, visible)
    }

    /// Hide every other view in the window, show the selected tab and apply the
    /// latest layout. Core calls this after `ensure_view` / `move_views`.
    pub fn show_tab(&self, window_label: &str, tab_id: &str) -> Result<(), BrowserError> {
        self.inner.show_tab(window_label, tab_id)
    }

    /// Hide all native views in a window (mode switch, unmount, release).
    pub fn hide_window_views(&self, window_label: &str) -> Result<(), BrowserError> {
        self.inner.hide_window_views(window_label)
    }

    /// Move existing views to another browser window without reloading them
    /// (Linux: reparent the WebKit widget inside the target GtkFixed). Moved
    /// views are hidden until Core calls `show_tab`.
    pub fn move_views(
        &self,
        tab_ids: &[String],
        target_window: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        self.inner.move_views(tab_ids, target_window, rect, visible)
    }

    /// Destroy one tab's native view. Idempotent.
    pub fn destroy_view(&self, tab_id: &str) {
        self.inner.destroy_view(tab_id)
    }

    /// Destroy all views of a window, remove its overlay container and layout
    /// records. Idempotent; safe after the GTK window is already gone.
    pub fn destroy_window(&self, window_label: &str) {
        self.inner.destroy_window(window_label)
    }

    /// Clear this profile's WebKit site data (cookies, local storage, IndexedDB,
    /// caches) and remove its isolated site directory. Returns `STORAGE_FAILED`
    /// when the engine refuses or the directory cannot be removed.
    pub fn clear_site_data(&self) -> Result<(), BrowserError> {
        self.inner.clear_site_data()
    }

    /// Actual engine version string, e.g. `WebKitGTK 2.52.6`.
    #[allow(dead_code)]
    pub fn engine_version(&self) -> String {
        self.inner.engine_version()
    }
}
