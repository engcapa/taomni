//! Capability-limited driver for platforms whose native WebView driver is not
//! implemented in this change (Windows WebView2, macOS WKWebView).
//!
//! This module never pretends native isolation, proxy routing, permission
//! denial or download interception are available: `caps()` reports a limited
//! capability set with an explicit reason, so Core keeps local HTML and
//! trusted app surfaces working while declining remote page views with an
//! honest limitation. No Wry window is created here because Wry/GTK injects
//! `window.ipc`, and a WebView2/WKWebView path must be built and verified on
//! its own target runner before it can be advertised.

use crate::browser::driver::{DriverSink, LeaveProbeOutcome, LeaveProtection, ViewSpec};
use crate::browser::model::{
    BrowserError, BrowserRect, Caps, EngineDownloadState, EngineDownloadStatus, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use crate::runtime::paths::ProfilePaths;
use tauri::AppHandle;

#[cfg(target_os = "windows")]
const ENGINE: &str = "WebView2";
#[cfg(target_os = "macos")]
const ENGINE: &str = "WKWebView";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const ENGINE: &str = "native-webview";

const DETAIL: &str = "platform-unimplemented";

fn unsupported() -> BrowserError {
    BrowserError::new(ErrorCode::Unsupported, false).detail(DETAIL)
}

/// Limited-capability platform driver. All fields are inert; the type exists
/// to keep `browser::driver::Driver` compiling on non-Linux targets.
pub struct PlatformDriver {
    _paths: ProfilePaths,
}

impl PlatformDriver {
    pub(crate) fn download_driver_id(&self) -> u64 {
        0
    }

    pub fn new(paths: ProfilePaths) -> Self {
        Self { _paths: paths }
    }

    pub fn caps(&self) -> Caps {
        let mut caps = Caps::limited(ENGINE, DETAIL);
        caps.limitations
            .push(crate::browser::model::CapabilityLimitation {
                capability: "web-view-driver".into(),
                code: "UNSUPPORTED".into(),
                detail_id: DETAIL.into(),
            });
        caps
    }

    pub fn engine_version(&self) -> String {
        format!("{ENGINE} (native driver unavailable)")
    }

    pub fn attach(&self, _app: AppHandle, _sink: DriverSink) {}

    pub fn set_proxy(&self, _route: ResolvedEgress) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn block_network(&self) -> Result<(), BrowserError> {
        Ok(())
    }

    pub fn accept_engine_download(&self, _transfer_id: &str) -> Result<(), BrowserError> {
        Err(BrowserError::unavailable("engine-unavailable"))
    }

    pub fn engine_download_status(
        &self,
        _transfer_id: &str,
    ) -> Result<EngineDownloadStatus, BrowserError> {
        Ok(EngineDownloadStatus {
            state: EngineDownloadState::Unknown,
            received_bytes: 0,
            total_bytes: None,
            failure: None,
        })
    }

    pub fn cancel_engine_download(&self, _transfer_id: &str) -> Result<(), BrowserError> {
        Ok(())
    }

    pub fn probe_leave(&self, _tab_ids: &[String]) -> Result<Vec<LeaveProtection>, BrowserError> {
        Err(BrowserError::new(ErrorCode::Unavailable, false).detail("leave-probe-unsupported"))
    }

    /// This platform cannot probe `beforeunload` non-destructively, so every
    /// loaded page is reported as `Unknown` and Core asks for an explicit
    /// impact confirmation instead of assuming the page is safe to destroy.
    pub fn probe_leave_outcome(
        &self,
        tab_ids: &[String],
    ) -> Result<LeaveProbeOutcome, BrowserError> {
        Ok(LeaveProbeOutcome::Unknown {
            tab_ids: tab_ids.to_vec(),
        })
    }

    pub fn held_views(&self, _tab_ids: &[String]) -> Result<Vec<String>, BrowserError> {
        Err(BrowserError::new(ErrorCode::Unavailable, false).detail("held-views-unsupported"))
    }

    pub fn ensure_view(&self, _app: &AppHandle, _spec: ViewSpec) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn navigate(
        &self,
        _tab_id: &str,
        _url: &str,
        _view_epoch: u64,
    ) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn back(&self, _tab_id: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn forward(&self, _tab_id: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn reload(&self, _tab_id: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn stop(&self, _tab_id: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn set_zoom(&self, _tab_id: &str, _zoom: f64) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn find(&self, _tab_id: &str, _text: &str, _forward: bool) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn clear_find(&self, _tab_id: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn focus(&self, _window_label: &str, _tab_id: Option<&str>) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn set_window_layout(
        &self,
        _window_label: &str,
        _rect: BrowserRect,
        _visible: bool,
    ) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn show_tab(&self, _window_label: &str, _tab_id: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn hide_window_views(&self, _window_label: &str) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn move_views(
        &self,
        _tab_ids: &[String],
        _target_window: &str,
        _rect: BrowserRect,
        _visible: bool,
    ) -> Result<(), BrowserError> {
        Err(unsupported())
    }

    pub fn destroy_view(&self, _tab_id: &str) {}

    pub(crate) fn destroy_rejected_view(
        &self,
        _tab_id: &str,
        _token: u64,
    ) -> Result<bool, BrowserError> {
        Err(unsupported())
    }

    pub fn destroy_window(&self, _window_label: &str) {}

    pub fn clear_site_data(&self) -> Result<(), BrowserError> {
        Err(unsupported())
    }
}
