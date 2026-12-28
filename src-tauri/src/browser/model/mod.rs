//! Wire and persistence models for the built-in desktop browser.
//!
//! Field names are camelCase on the wire (design §5.1). The types are split by
//! responsibility so each file stays reviewable: core errors/capabilities here,
//! tab/snapshot/preferences in `state`, download tasks in `download`, and
//! action/event payloads in `action`. All are re-exported below.

pub mod action;
pub mod download;
pub mod state;
pub use action::*;
pub use download::*;
pub use state::*;

use serde::{Deserialize, Serialize};

pub const BROWSER_PROTOCOL: u32 = 1;
pub const CHECKPOINT_SCHEMA: u32 = 1;
pub const PREFERENCES_SCHEMA: u32 = 1;
pub const MAX_ZOOM: f64 = 2.0;
pub const MIN_ZOOM: f64 = 0.5;
pub const DEFAULT_ZOOM: f64 = 1.0;
pub const ZOOM_LEVELS: [f64; 10] = [0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
pub const DEFAULT_SEARCH_TEMPLATE: &str = "https://www.bing.com/search?q={query}";
pub const GOOGLE_SEARCH_TEMPLATE: &str = "https://www.google.com/search?q={query}";
pub const DUCKDUCKGO_SEARCH_TEMPLATE: &str = "https://duckduckgo.com/?q={query}";
pub const HISTORY_RETENTION_DAYS: i64 = 30;
pub const HISTORY_RETENTION_MS: i64 = HISTORY_RETENTION_DAYS * 24 * 60 * 60 * 1000;
pub const MAX_HISTORY_LIMIT: u32 = 200;
pub const MAX_RECENT_CLOSED: usize = 25;
pub use crate::viewer::local_html::LOCAL_HTML_LIMIT;
pub use crate::viewer::local_html::live::MAX_LOCAL_PREVIEWS;
pub const DOWNLOAD_OFFER_TTL_MS: u64 = 120_000;
pub const TRANSFER_TIMEOUT_MS: u64 = 10_000;
pub const OPEN_REQUEST_TIMEOUT_MS: u64 = 10_000;

/// Display names read from the certificate presented for this failed
/// navigation. Never contains certificate DER/PEM, keys or free-form errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedCertificate {
    pub subject: Option<String>,
    pub issuer: Option<String>,
}

/// Unified browser error (design §5.1). `message` is optional and only carries
/// safe, user-actionable context; URLs and native exception text never appear.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserError {
    pub code: ErrorCode,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<FailedCertificate>,
    /// Original client request id when the error answers a request-bearing
    /// identity/decision command (DEC-01).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl BrowserError {
    pub fn new(code: ErrorCode, retryable: bool) -> Self {
        Self {
            code,
            retryable,
            detail_id: None,
            message: None,
            certificate: None,
            request_id: None,
        }
    }

    pub fn detail(mut self, detail_id: impl Into<String>) -> Self {
        self.detail_id = Some(detail_id.into());
        self
    }

    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    pub fn request(mut self, request_id: impl Into<String>) -> Self {
        self.request_id = Some(request_id.into());
        self
    }

    pub fn unavailable(detail_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unavailable, false).detail(detail_id)
    }

    pub fn stale_owner(detail_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::StaleOwner, true).detail(detail_id)
    }

    pub fn invalid_url(detail_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidUrl, false).detail(detail_id)
    }

    pub fn policy_denied(detail_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::PolicyDenied, false).detail(detail_id)
    }

    pub fn storage(detail_id: impl Into<String>) -> Self {
        Self::new(ErrorCode::StorageFailed, true).detail(detail_id)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    Unavailable,
    StaleOwner,
    Unsupported,
    InvalidUrl,
    PolicyDenied,
    ProxyFailed,
    TlsFailed,
    Timeout,
    Cancelled,
    StorageFailed,
    SourceChanged,
    IntegrityFailed,
    EngineCrashed,
    NotFound,
    TooLarge,
    OverwriteRequired,
    Exists,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityLimitation {
    pub capability: String,
    pub code: String,
    pub detail_id: String,
}

/// Capability projection reported by the platform adapter (design §6.1).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    pub isolated: bool,
    pub routes: Vec<String>,
    pub persistent_sites: bool,
    pub live_move: bool,
    pub find: bool,
    pub download_kinds: Vec<String>,
    pub engine: String,
    pub limitations: Vec<CapabilityLimitation>,
    /// Extended per-capability state (DEC-01). Absent in older payloads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<crate::browser::identity::CapabilityState>,
}

impl Caps {
    pub fn limited(engine: impl Into<String>, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        Self {
            isolated: false,
            routes: Vec::new(),
            persistent_sites: false,
            live_move: false,
            find: false,
            download_kinds: Vec::new(),
            engine: engine.into(),
            limitations: vec![CapabilityLimitation {
                capability: "isolated".into(),
                code: "UNAVAILABLE".into(),
                detail_id: detail,
            }],
            capabilities: Vec::new(),
        }
    }

    pub fn linux_webkit(engine: impl Into<String>) -> Self {
        Self {
            isolated: true,
            routes: vec!["app".into(), "custom".into(), "none".into()],
            persistent_sites: true,
            live_move: true,
            find: true,
            download_kinds: vec!["managed-get".into(), "native-response".into()],
            engine: engine.into(),
            limitations: Vec::new(),
            capabilities: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_serialize_with_design_codes_and_camel_case() {
        let error = BrowserError::invalid_url("address").detail("bad-scheme");
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["code"], "INVALID_URL");
        assert_eq!(value["retryable"], false);
        assert_eq!(value["detailId"], "bad-scheme");
        assert!(value.get("requestId").is_none());
        let errored = error.request("req-1");
        assert_eq!(
            serde_json::to_value(&errored).unwrap()["requestId"],
            "req-1"
        );
    }

    #[test]
    fn older_caps_payloads_without_capabilities_deserialize() {
        let legacy = serde_json::json!({
            "isolated": true,
            "routes": ["none"],
            "persistentSites": false,
            "liveMove": true,
            "find": true,
            "downloadKinds": ["managed-get"],
            "engine": "legacy",
            "limitations": []
        });
        let caps: Caps = serde_json::from_value(legacy).unwrap();
        assert!(caps.capabilities.is_empty());
        assert!(
            serde_json::to_string(&caps)
                .unwrap()
                .find("capabilities")
                .is_none()
        );
    }

    #[test]
    fn capability_projection_reports_missing_isolation() {
        let caps = Caps::limited("none", "engine-unavailable");
        assert!(!caps.isolated);
        assert!(caps.routes.is_empty());
        assert_eq!(caps.limitations[0].detail_id, "engine-unavailable");
        let caps = Caps::linux_webkit("WebKitGTK");
        assert!(caps.isolated);
        assert!(caps.live_move);
        assert!(caps.find);
    }
}
