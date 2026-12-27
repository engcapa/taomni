//! Download task, offer, decision and delta projections.

use super::BrowserError;
use serde::{Deserialize, Serialize};

/// How a native download request is fulfilled (R08).
///
/// Only a request proven to be an anonymous, replay-safe public `GET` may use
/// the independent managed client. Everything whose identity depends on the
/// native engine (cookies, authorization, redirects, one-time URLs, unknown or
/// non-`GET` methods) is captured by the engine itself and never re-issued.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadTransport {
    /// Replay-safe anonymous public `GET`: Core may re-issue it through the
    /// independent managed client (`offer.kind = "managed-get"`).
    #[default]
    ManagedGet,
    /// The native engine owns the response. Core must make no second request
    /// and instead imports the engine-captured private temp file
    /// (`offer.kind = "native-response"`).
    EngineManaged,
}

impl DownloadTransport {
    /// Wire value of `DownloadOffer.kind` for this transport.
    pub fn offer_kind(self) -> &'static str {
        match self {
            Self::ManagedGet => "managed-get",
            Self::EngineManaged => "native-response",
        }
    }

    pub fn from_offer_kind(kind: &str) -> Self {
        match kind {
            "native-response" | "engine-managed" => Self::EngineManaged,
            _ => Self::ManagedGet,
        }
    }
}

/// Lifecycle of an engine-owned download as reported by the native driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineDownloadState {
    Running,
    Finished,
    Failed,
    Cancelled,
    Unknown,
}

/// Snapshot of one engine-managed transfer. Carries no URLs, header values or
/// paths: only progress and a stable failure detail id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDownloadStatus {
    pub state: EngineDownloadState,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    /// Stable detail id (e.g. `cancelled`, `network`, `storage`), never raw
    /// native error text, URLs or headers.
    pub failure: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Choosing,
    Connecting,
    Downloading,
    Verifying,
    Completed,
    Pausing,
    Paused,
    Cancelling,
    Cancelled,
    Failed,
    NeedsSource,
    RestartRequired,
}

impl DownloadState {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Choosing
                | Self::Connecting
                | Self::Downloading
                | Self::Verifying
                | Self::Pausing
                | Self::Paused
                | Self::Cancelling
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::Cancelled
                | Self::Failed
                | Self::NeedsSource
                | Self::RestartRequired
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadVerifier {
    /// `etag`, `lastModified` or `none`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl Default for DownloadVerifier {
    fn default() -> Self {
        Self {
            kind: "none".into(),
            value: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    pub id: String,
    pub file_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_host: Option<String>,
    pub state: DownloadState,
    /// Which transfer owner fulfils this task (`managed-get` vs engine capture).
    #[serde(default)]
    pub transport: DownloadTransport,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_per_second: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum_kind: Option<String>,
    pub verifier: DownloadVerifier,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_cancel: bool,
    pub can_retry: bool,
    pub can_cleanup: bool,
    pub route: String,
    pub route_changed: bool,
    pub restarted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<BrowserError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_reason: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
    pub version: u64,
}

/// A short-lived native download offer. No URL is exposed to the renderer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadOffer {
    pub offer_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Origin only: no credentials, resource, query, fragment or local path.
    pub source_origin: String,
    pub suggested_name: String,
    pub size: Option<u64>,
    pub mime: Option<String>,
    /// `managed-get` or `native-response`.
    pub kind: String,
    pub created_at: u64,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDecision {
    pub decision_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning_code: Option<String>,
    /// A risk, overwrite, publish-target, route, cleanup or restart decision.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_code: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDelta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<DownloadTask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<DownloadOffer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<DownloadDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_offer_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_decision_id: Option<String>,
}
