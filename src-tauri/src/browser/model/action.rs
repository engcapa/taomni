//! Browser IPC action, open-request and targeted-event payloads.

use super::{BrowserNetworkPreferences, BrowserPreferences, BrowserRect, BrowserSnapshot, Caps};
use crate::browser::identity::BrowserBinding;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserOpenRequest {
    pub request_id: String,
    pub source: String,
    pub resource: OpenResource,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum OpenResource {
    Home,
    Web { url: String },
    Local { grant_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserOpenResult {
    pub operation_id: String,
    pub disposition: OpenDisposition,
    /// Optional authoritative target tab (set for local HTML opens and for
    /// web links that create a tab) so callers can hold a stable reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OpenDisposition {
    Opened,
    Focused,
    Queued,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserMount {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_handoffs: Vec<String>,
    pub lease_id: String,
    pub epoch: u64,
    pub group_id: String,
    pub caps: Caps,
    pub snapshot: BrowserSnapshot,
    /// Optional window/context/lease binding (DEC-01). Older clients ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<BrowserBinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserApplyResult {
    pub accepted: bool,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

impl BrowserApplyResult {
    pub fn accepted(revision: u64) -> Self {
        Self {
            accepted: true,
            revision,
            operation_id: None,
            result: None,
        }
    }

    pub fn with_result(revision: u64, result: Value) -> Self {
        Self {
            accepted: true,
            revision,
            operation_id: None,
            result: Some(result),
        }
    }

    pub fn conflict(revision: u64) -> Self {
        Self {
            accepted: false,
            revision,
            operation_id: None,
            result: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLocalGrant {
    pub grant_id: String,
    pub path: String,
    pub name: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPreferencesWriteResult {
    pub accepted: bool,
    pub conflict: bool,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferences: Option<BrowserPreferences>,
    /// Present when the browser proxy switch would rebuild live views and the
    /// shell must confirm the destructive impact first (S04/S02).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leave_required: Option<BrowserLeaveRequirement>,
}

/// One page the shell must confirm before a destructive proxy rebuild.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLeaveItem {
    pub tab_id: String,
    /// Sanitized `scheme://host[:port]` origin only.
    pub source: String,
}

/// Stateless confirmation requirement for a proxy switch that rebuilds views.
/// `token` binds the confirmation to the exact revision, target route, live
/// views and leave probe; a retry must echo it with `confirmedLeave`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLeaveRequirement {
    pub token: String,
    /// `needs-confirm` (page leave guard) or `unknown` (platform could not
    /// verify; explicit impact confirmation required).
    pub state: String,
    pub items: Vec<BrowserLeaveItem>,
    pub platform_leave_supported: bool,
    pub rebuild_views: Vec<String>,
}

/// Frozen local-document snapshot supplied by the shell for a destructive
/// close/transfer preflight (review R02/R05). Core validates the canonical
/// path, read-only flag, dirty state and version against its local tab state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalDocSnapshot {
    pub tab_id: String,
    pub path: String,
    #[serde(default)]
    pub edit_version: u64,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub read_only: bool,
    /// Pre-collected decision for destructive transfer preflight:
    /// `"saved"` or `"discarded"`. Required when `dirty=true` in
    /// `transfer.prepare`; absent/`none` for `close.prepare`.
    #[serde(default)]
    pub decision: Option<String>,
}

/// Per-document decision returned with `close.commit` after the shell resolved
/// save/discard/cancel for every dirty local document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalDocDecision {
    pub tab_id: String,
    #[serde(default)]
    pub edit_version: u64,
    /// `"saved"`, `"discarded"` or `"cancelled"`.
    pub decision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BrowserAction {
    #[serde(rename = "permission.answer")]
    PermissionAnswer {
        tab_id: String,
        request: String,
        choice: taomni_browser_routing::site_permissions::Choice,
    },
    #[serde(rename = "protocol.details")]
    ProtocolDetails {
        tab_id: String,
        request: String,
        #[serde(default)]
        reveal: bool,
    },
    #[serde(rename = "popup.answer")]
    PopupAnswer {
        tab_id: String,
        request: String,
        decision: String,
    },
    Create {
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        active: Option<bool>,
        #[serde(default)]
        pinned: Option<bool>,
        #[serde(default)]
        background: Option<bool>,
    },
    Select {
        tab_id: String,
    },
    Move {
        tab_id: String,
        to_index: usize,
    },
    Pin {
        tab_id: String,
        #[serde(default)]
        pinned: Option<bool>,
    },
    #[serde(rename = "tab.claim")]
    TabClaim {
        tab_id: String,
    },
    Navigate {
        tab_id: String,
        url: String,
    },
    Back {
        tab_id: String,
    },
    Forward {
        tab_id: String,
    },
    Reload {
        tab_id: String,
    },
    Stop {
        tab_id: String,
    },
    Zoom {
        tab_id: String,
        #[serde(default)]
        delta: Option<i32>,
        #[serde(default)]
        reset: Option<bool>,
    },
    Find {
        tab_id: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        direction: Option<String>,
        #[serde(default)]
        clear: Option<bool>,
    },
    Close {
        tab_id: String,
    },
    CloseOthers {
        tab_id: String,
    },
    CloseRight {
        tab_id: String,
    },
    CloseAll,
    #[serde(rename = "close.prepare")]
    ClosePrepare {
        /// `"tab"`, `"others"`, `"right"`, `"all"` or `"window"`.
        kind: String,
        #[serde(default)]
        tab_id: Option<String>,
        #[serde(default)]
        docs: Vec<LocalDocSnapshot>,
    },
    #[serde(rename = "close.commit")]
    CloseCommit {
        operation_id: String,
        #[serde(default)]
        decisions: Vec<LocalDocDecision>,
        #[serde(default)]
        confirmed_leave: Vec<String>,
    },
    #[serde(rename = "close.cancel")]
    CloseCancel {
        operation_id: String,
    },
    Reopen,
    Layout(LayoutAction),
    Focus {
        target: String,
        #[serde(default)]
        tab_id: Option<String>,
    },
    #[serde(rename = "local.open")]
    LocalOpen(LocalOpenAction),
    #[serde(rename = "local.reload")]
    LocalReload {
        tab_id: String,
    },
    #[serde(rename = "local.network")]
    LocalNetwork {
        tab_id: String,
        allow: bool,
    },
    #[serde(rename = "session.restore")]
    SessionRestore {
        #[serde(default)]
        generation: Option<u64>,
    },
    #[serde(rename = "session.defer")]
    SessionDefer,
    #[serde(rename = "session.discard")]
    SessionDiscard,
    #[serde(rename = "history.read")]
    HistoryRead {
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        site: Option<String>,
    },
    #[serde(rename = "history.remove")]
    HistoryRemove {
        id: String,
    },
    #[serde(rename = "history.clear")]
    HistoryClear {
        #[serde(default)]
        clear_restore: Option<bool>,
        #[serde(default)]
        clear_site_data: Option<bool>,
        #[serde(default)]
        clear_download_records: Option<bool>,
    },
    #[serde(rename = "library.read")]
    LibraryRead,
    #[serde(rename = "library.apply")]
    LibraryApply {
        operation: LibraryOperation,
    },
    #[serde(rename = "siteData.clear")]
    SiteDataClear,
    #[serde(rename = "preferences.read")]
    PreferencesRead,
    #[serde(rename = "preferences.write")]
    PreferencesWrite {
        expected_revision: u64,
        preferences: BrowserPreferences,
        #[serde(default)]
        confirmed_leave: Vec<String>,
        #[serde(default)]
        leave_token: Option<String>,
    },
    #[serde(rename = "network.read")]
    NetworkRead,
    #[serde(rename = "network.write")]
    NetworkWrite {
        network: BrowserNetworkPreferences,
        #[serde(default)]
        confirmed_leave: Vec<String>,
        #[serde(default)]
        leave_token: Option<String>,
    },
    #[serde(rename = "transfer.prepare")]
    TransferPrepare {
        tab_ids: Vec<String>,
        target: String,
        #[serde(default)]
        docs: Vec<LocalDocSnapshot>,
    },
    #[serde(rename = "transfer.confirm")]
    TransferConfirm {
        transfer_id: String,
        #[serde(default)]
        confirmed_leave: Vec<String>,
    },
    #[serde(rename = "transfer.ready")]
    TransferReady {
        transfer_id: String,
    },
    #[serde(rename = "transfer.abort")]
    TransferAbort {
        transfer_id: String,
    },
    #[serde(rename = "download.choose")]
    DownloadChoose {
        offer_id: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        overwrite: Option<bool>,
    },
    #[serde(rename = "download.pause")]
    DownloadPause {
        task_id: String,
    },
    #[serde(rename = "download.resume")]
    DownloadResume {
        task_id: String,
    },
    #[serde(rename = "download.cancel")]
    DownloadCancel {
        task_id: String,
    },
    #[serde(rename = "download.retry")]
    DownloadRetry {
        task_id: String,
    },
    #[serde(rename = "download.removeRecord")]
    DownloadRemoveRecord {
        task_id: String,
    },
    #[serde(rename = "download.cleanup")]
    DownloadCleanup {
        task_id: String,
    },
    #[serde(rename = "download.reveal")]
    DownloadReveal {
        task_id: String,
    },
    #[serde(rename = "download.answer")]
    DownloadAnswer {
        decision_id: String,
        choice: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LayoutAction {
    pub rect: BrowserRect,
    pub visible: bool,
    pub layout_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalOpenAction {
    #[serde(default)]
    pub tab_id: Option<String>,
    pub grant_id: String,
    #[serde(default)]
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LibraryOperation {
    Add {
        title: String,
        url: String,
    },
    Update {
        id: String,
        title: String,
        url: String,
    },
    Remove {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserChange {
    pub epoch: u64,
    pub group_id: String,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nav_id: Option<u64>,
    pub kind: String,
    pub delta: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenRequestEvent {
    pub operation_id: String,
    pub group_id: String,
    pub resource: OpenResource,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesEvent {
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommandEvent {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FindDelta {
    pub tab_id: String,
    pub nav_id: u64,
    pub query: String,
    pub matches: i32,
    pub current: i32,
    pub failed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NoticeDelta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_wire_names_follow_the_design_contract() {
        let action: BrowserAction =
            serde_json::from_str(r#"{"type":"local.open","grantId":"g1","tabId":"t1"}"#).unwrap();
        assert!(matches!(action, BrowserAction::LocalOpen(_)));
        let action: BrowserAction =
            serde_json::from_str(r#"{"type":"transfer.prepare","tabIds":["a"],"target":"main"}"#)
                .unwrap();
        assert!(matches!(action, BrowserAction::TransferPrepare { .. }));
        let action: BrowserAction =
            serde_json::from_str(r#"{"type":"download.choose","offerId":"o1"}"#).unwrap();
        assert!(matches!(action, BrowserAction::DownloadChoose { .. }));
        let action: BrowserAction =
            serde_json::from_str(r#"{"type":"session.restore","generation":3}"#).unwrap();
        assert!(matches!(action, BrowserAction::SessionRestore { .. }));
        let action: BrowserAction =
            serde_json::from_str(r#"{"type":"library.apply","operation":{"kind":"add","title":"T","url":"https://example.org/"}}"#)
                .unwrap();
        assert!(matches!(action, BrowserAction::LibraryApply { .. }));
        let action: BrowserAction = serde_json::from_str(r#"{"type":"preferences.read"}"#).unwrap();
        assert!(matches!(action, BrowserAction::PreferencesRead));
        let action: BrowserAction =
            serde_json::from_str(r#"{"type":"history.clear","clearRestore":true}"#).unwrap();
        assert!(matches!(action, BrowserAction::HistoryClear { .. }));
    }

    #[test]
    fn open_resource_wire_shapes_match_the_contract() {
        let home: OpenResource = serde_json::from_str(r#"{"kind":"home"}"#).unwrap();
        assert_eq!(home, OpenResource::Home);
        let local: OpenResource =
            serde_json::from_str(r#"{"kind":"local","grantId":"abc"}"#).unwrap();
        assert_eq!(
            local,
            OpenResource::Local {
                grant_id: "abc".into()
            }
        );
        let web: OpenResource =
            serde_json::from_str(r#"{"kind":"web","url":"https://example.org/"}"#).unwrap();
        assert_eq!(
            web,
            OpenResource::Web {
                url: "https://example.org/".into()
            }
        );
    }
}
