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
    /// Core-owned view generation. Every new navigation/rebuild passes a fresh
    /// value so queued callbacks from a retired view cannot match the current
    /// tab state.
    pub view_epoch: u64,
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
        protocol: Option<taomni_browser_routing::protocol::Details>,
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
    /// Main-resource evidence resolved at the actual top-level commit.
    LoadCommittedWithMethod {
        tab_id: String,
        url: String,
        method: Option<String>,
    },
    LoadFinished {
        tab_id: String,
        url: String,
    },
    /// The engine observed an unverifiable top-level document. The opaque
    /// token is owned by that native view/navigation; never include its URI.
    DocumentRejected {
        tab_id: String,
        token: u64,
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
    SitePermission {
        tab_id: String,
        window: String,
        request: String,
        origin: String,
        kind: String,
    },
    PermissionDenied {
        tab_id: String,
        kind: String,
    },
    /// Native operation with immutable physical-view/owner/route evidence.
    NativeDownload {
        binding: Option<super::download::origin::NativeDownloadBinding>,
        event: Box<DriverEvent>,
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

/// Runtime-only marker for a rejected native document. Each fresh rejection
/// has a process-unique token, so a replacement view cannot match an old
/// callback even when its tab id is unchanged. Quarantine is sticky for this
/// native view: admission, start, cancel/fail/download, late valid URIs and KVO
/// updates can never clear it. A replacement view starts with a fresh guard.
#[cfg(any(test, windows, target_os = "linux", target_os = "macos"))]
#[derive(Default)]
pub(crate) struct DocumentGuard {
    pub(crate) development_origin: taomni_browser_routing::address_space::DevelopmentOrigin,
    web_started: bool,
    rejected: Option<u64>,
    quarantined: bool,
    download_binding: Option<super::download::origin::NativeDownloadBinding>,
}

#[cfg(any(test, windows, target_os = "linux", target_os = "macos"))]
impl DocumentGuard {
    /// Preparing a native call removes the initial-blank exemption, but is
    /// not proof that a new navigation started. Keep any pending cleanup
    /// token if the call fails or the engine never begins the navigation.
    pub(crate) fn prepare_web(&mut self) {
        self.web_started = true;
    }

    /// The engine accepted or began an admissible navigation. This removes the
    /// initial-blank exemption but never discards a rejection/quarantine: a
    /// started navigation may still fail, be cancelled or become a download.
    pub(crate) fn begin_web(&mut self) {
        self.prepare_web();
    }

    /// The engine committed/finished a validated document. A quarantined view
    /// cannot be rehabilitated in place; only a fresh native view is usable.
    pub(crate) fn accept_web_document(&mut self) {
        if self.quarantined {
            self.prepare_web();
            return;
        }
        self.begin_web();
    }

    pub(crate) fn bind_download(
        &mut self,
        driver: u64,
        view: u64,
        tab: &str,
        owner: &str,
        route_key: String,
    ) {
        self.invalidate_download();
        self.download_binding = Some(super::download::origin::NativeDownloadBinding::new(
            driver, view, tab, owner, route_key,
        ));
    }

    pub(crate) fn download_binding(
        &self,
    ) -> Option<super::download::origin::NativeDownloadBinding> {
        self.download_binding
            .as_ref()
            .filter(|binding| binding.is_live())
            .cloned()
    }

    pub(crate) fn invalidate_download(&mut self) {
        if let Some(binding) = self.download_binding.take() {
            binding.invalidate();
        }
    }

    pub(crate) fn transfer_download_owner(&mut self, owner: &str) {
        self.download_binding = self
            .download_binding
            .as_ref()
            .and_then(|binding| binding.transfer(owner));
    }

    pub(crate) fn quarantined(&self) -> bool {
        self.quarantined
    }

    pub(crate) fn initial_blank_allowed(&self) -> bool {
        !self.web_started
    }

    pub(crate) fn reject(&mut self, raw_uri: &str) -> Option<u64> {
        use super::platform::decide::{NavigationVerdict, classify_navigation_url};
        if policy::validate_web_url(raw_uri).is_ok() {
            self.accept_web_document();
            return None;
        }
        if self.initial_blank_allowed()
            && classify_navigation_url(raw_uri) == NavigationVerdict::AllowBlank
        {
            return None;
        }
        self.quarantine()
    }

    /// Quarantine an actual live view whose document identity cannot be admitted.
    pub(crate) fn quarantine(&mut self) -> Option<u64> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if self.rejected.is_some() {
            return None;
        }
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        self.rejected = Some(token);
        self.quarantined = true;
        self.invalidate_download();
        Some(token)
    }

    pub(crate) fn matches(&self, token: u64) -> bool {
        self.rejected == Some(token)
    }
}

#[cfg(any(test, windows, target_os = "linux", target_os = "macos"))]
impl Drop for DocumentGuard {
    fn drop(&mut self) {
        self.invalidate_download();
    }
}

#[cfg(test)]
mod document_guard_tests {
    use super::DocumentGuard;

    #[test]
    fn initial_blank_is_not_a_later_top_level_exemption() {
        let mut guard = DocumentGuard::default();
        assert!(guard.reject("about:blank").is_none());
        guard.begin_web();
        assert!(!guard.initial_blank_allowed());
        let token = guard.reject("about:blank").unwrap();
        assert!(guard.matches(token));
        assert!(guard.reject("about:blank").is_none());
        // Start/admission never clears the sticky marker; a late valid
        // document/KVO URL cannot unquarantine this native view either.
        guard.begin_web();
        assert!(guard.matches(token));
        assert!(guard.quarantined());
        guard.accept_web_document();
        assert!(guard.matches(token));
        assert!(guard.quarantined());
        assert!(guard.reject("https://example.org/late").is_none());
        assert!(guard.quarantined());
        assert!(guard.matches(token));
    }

    #[test]
    fn preparing_starting_failing_or_downloading_preserves_cleanup() {
        let mut guard = DocumentGuard::default();
        guard.prepare_web();
        assert!(!guard.initial_blank_allowed());
        let token = guard.reject("about:blank").unwrap();

        // A native API call may return an error or never emit a start event.
        guard.prepare_web();
        assert!(guard.matches(token));
        assert!(guard.quarantined());

        // Admission/start (including a policy that becomes a download) and a
        // later cancellation/failure never supersede the rejection.
        guard.begin_web();
        assert!(guard.matches(token));
        assert!(guard.quarantined());
        guard.prepare_web();
        assert!(guard.matches(token));
        assert!(guard.quarantined());
        assert!(guard.reject("file:///blocked").is_none());
        assert!(guard.matches(token));
        assert!(guard.quarantined());
    }

    #[test]
    fn stale_token_cannot_match_a_rebuilt_view_or_later_navigation() {
        let mut old = DocumentGuard::default();
        old.begin_web();
        let first = old.reject("file:///blocked").unwrap();
        let mut new = DocumentGuard::default();
        new.begin_web();
        assert!(!new.matches(first));
        assert!(!new.quarantined());
        let second = new.reject("about:blank").unwrap();
        assert_ne!(first, second);
        assert!(!new.matches(first));
        assert!(new.matches(second));
        new.begin_web();
        assert!(new.matches(second));
        assert!(new.quarantined());
        new.accept_web_document();
        assert!(new.matches(second));
        assert!(new.quarantined());
    }
}

impl DriverEvent {
    /// Primary tab this event belongs to. Core uses it to discard callbacks
    /// stamped with a retired view epoch.
    pub(crate) fn tab_id(&self) -> Option<&str> {
        match self {
            DriverEvent::NativeDownload { event, .. } => event.tab_id(),
            #[cfg(windows)]
            DriverEvent::Popup { tab_id, .. } | DriverEvent::PopupClosed { tab_id, .. } => {
                Some(tab_id)
            }
            DriverEvent::LoadStarted { tab_id, .. }
            | DriverEvent::LoadCommitted { tab_id, .. }
            | DriverEvent::LoadCommittedWithMethod { tab_id, .. }
            | DriverEvent::LoadFinished { tab_id, .. }
            | DriverEvent::DocumentRejected { tab_id, .. }
            | DriverEvent::LoadFailed { tab_id, .. }
            | DriverEvent::TitleChanged { tab_id, .. }
            | DriverEvent::UriChanged { tab_id, .. }
            | DriverEvent::HistoryChanged { tab_id, .. }
            | DriverEvent::NewWindowRequest { tab_id, .. }
            | DriverEvent::ExternalProtocol { tab_id, .. }
            | DriverEvent::SitePermission { tab_id, .. }
            | DriverEvent::PermissionDenied { tab_id, .. }
            | DriverEvent::DownloadRequested { tab_id, .. }
            | DriverEvent::DownloadRejected { tab_id, .. }
            | DriverEvent::NewWindowBlocked { tab_id, .. }
            | DriverEvent::FindResult { tab_id, .. }
            | DriverEvent::Command { tab_id, .. }
            | DriverEvent::ProcessTerminated { tab_id } => Some(tab_id.as_str()),
        }
    }
}

/// Thread-safe event sink supplied by Core. View-scoped callbacks carry the
/// Core-issued view epoch; engine-wide notices (for example download evidence)
/// may omit it.
pub type DriverSink = Arc<dyn Fn(Option<u64>, DriverEvent) + Send + Sync>;

/// Native view driver. `Driver` is `Send + Sync`; all GTK/WebKit work is
/// marshalled to the main thread internally.
pub struct Driver {
    inner: PlatformDriver,
}

impl Driver {
    #[cfg(windows)]
    pub(crate) fn observe_owned_regular_exit(
        &self,
        app: &AppHandle,
    ) -> Result<Option<super::platform::windows::store_release::OwnedStoreRelease>, BrowserError>
    {
        self.inner.observe_owned_regular_exit(app)
    }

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

    pub(crate) fn certificate_facts(
        &self,
        tab: &str,
        epoch: u64,
        url: &str,
    ) -> Option<crate::browser::site::CertificateFacts> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.inner.certificate_facts(tab, epoch, url)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = (tab, epoch, url);
            None
        }
    }
    pub(crate) fn download_driver_id(&self) -> u64 {
        self.inner.download_driver_id()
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

    pub fn accept_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        self.inner.accept_engine_download(transfer_id)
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
    pub fn navigate(&self, tab_id: &str, url: &str, view_epoch: u64) -> Result<(), BrowserError> {
        let parsed = policy::validate_web_url(url)?;
        if policy::is_reserved_address(&parsed) {
            return Err(BrowserError::policy_denied("reserved-address"));
        }
        self.inner.navigate(tab_id, parsed.as_str(), view_epoch)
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

    /// Atomically verify the native rejection marker and destroy exactly that
    /// view on its owning UI thread. False means the event was superseded.
    pub(crate) fn destroy_rejected_view(
        &self,
        tab_id: &str,
        token: u64,
    ) -> Result<bool, BrowserError> {
        self.inner.destroy_rejected_view(tab_id, token)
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
    #[cfg(target_os = "linux")]
    pub(crate) fn sandbox_challenge(&self) -> Option<u64> {
        self.inner.sandbox_challenge()
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn accept_sandbox(&self, stamp: u64) -> bool {
        self.inner.accept_sandbox(stamp)
    }
    pub(crate) fn security_observations(
        &self,
        subject: Option<(&str, u64)>,
    ) -> super::security_report::Observed {
        #[cfg(target_os = "linux")]
        {
            self.inner.security_observations(subject)
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            subject
                .map(|(tab, epoch)| self.inner.view_observations(tab, epoch))
                .unwrap_or_default()
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            let _ = subject;
            Default::default()
        }
    }
    pub fn engine_version(&self) -> String {
        self.inner.engine_version()
    }
}
