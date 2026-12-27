//! Authoritative tab/group/snapshot, restore, preference and library models.

use super::download::{DownloadDecision, DownloadOffer, DownloadTask};
use super::{BrowserError, DEFAULT_SEARCH_TEMPLATE, PREFERENCES_SCHEMA};
use crate::proxy::AppProxyConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TabKind {
    Web,
    Local,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TabPhase {
    Blank,
    Deferred,
    Loading,
    Ready,
    Stopped,
    Failed,
    Crashed,
}

impl TabPhase {
    pub fn can_navigate_forward(self) -> bool {
        matches!(
            self,
            Self::Blank | Self::Deferred | Self::Ready | Self::Stopped
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalPreview {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::browser::local::project::Row>,
    pub url: String,
    pub token: String,
    pub allow_network: bool,
    pub proxy_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalTabSnapshot {
    pub path: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    pub allow_scripts: bool,
    pub allow_network: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<LocalPreview>,
    pub needs_open: bool,
    pub document_generation: u64,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_mode: Option<String>,
}

/// Method-aware retry target for a failed/crashed page (S04). A fresh `GET`
/// replay is only allowed when the original navigation method is known to be
/// GET; `POST` and engine-unknown methods are not replayable and must send the
/// user back to the origin instead of silently changing request semantics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RetryTarget {
    pub url: String,
    /// Normalized original method when known (`GET`, `POST`, ...); `None` means
    /// the engine did not report a method and replay is not safe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// True only when the original method is known to be `GET`.
    pub replayable: bool,
}

/// Authoritative tab projection (design §5.1). `committedUrl` is only written
/// after the native engine commits a navigation; `pendingUrl` carries the
/// requested target while a load is in flight or a restored page is deferred.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TabSnapshot {
    pub id: String,
    pub kind: TabKind,
    pub order: usize,
    pub pinned: bool,
    pub title: String,
    pub committed_url: Option<String>,
    pub pending_url: Option<String>,
    pub nav_id: u64,
    pub phase: TabPhase,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<BrowserError>,
    /// Present for failed/crashed pages that still have a retry target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry: Option<RetryTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalTabSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GroupSnapshot {
    pub id: String,
    pub window_label: String,
    pub active_tab_id: Option<String>,
    pub tabs: Vec<TabSnapshot>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RestoreStatus {
    Restorable,
    Unrestorable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreEntry {
    pub id: String,
    pub kind: TabKind,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub pinned: bool,
    pub zoom: f64,
    pub status: RestoreStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingRestoreSnapshot {
    pub generation: u64,
    pub entries: Vec<RestoreEntry>,
    pub prompt_dismissed: bool,
    pub total_restorable: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSnapshot {
    pub revision: u64,
    pub group: GroupSnapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_restore: Option<PendingRestoreSnapshot>,
    pub downloads: Vec<DownloadTask>,
    pub offers: Vec<DownloadOffer>,
    pub decisions: Vec<DownloadDecision>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserBookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub visited_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserNetworkPreferences {
    /// `app`, `custom` or `none`.
    pub mode: String,
    pub custom: AppProxyConfig,
}

impl BrowserNetworkPreferences {
    // Only new web profiles opt out of the application proxy. Local HTML
    // and recovery from invalid stored data retain the conservative default.
    pub fn web_default() -> Self {
        Self {
            mode: "none".into(),
            ..Self::default()
        }
    }
}

impl Default for BrowserNetworkPreferences {
    fn default() -> Self {
        Self {
            mode: "app".into(),
            custom: AppProxyConfig {
                enabled: true,
                ..AppProxyConfig::default()
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalHtmlPreferences {
    pub scripts: bool,
    /// `block` or `ask`.
    pub network_policy: String,
    pub network: BrowserNetworkPreferences,
}

impl Default for LocalHtmlPreferences {
    fn default() -> Self {
        Self {
            scripts: true,
            network_policy: "block".into(),
            network: BrowserNetworkPreferences::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPreferences {
    pub schema_version: u32,
    pub revision: u64,
    /// `internal` or `system`.
    pub link_target: String,
    pub search_template: String,
    pub network: BrowserNetworkPreferences,
    pub local_html: LocalHtmlPreferences,
}

impl Default for BrowserPreferences {
    fn default() -> Self {
        Self {
            schema_version: PREFERENCES_SCHEMA,
            revision: 0,
            link_target: "internal".into(),
            search_template: DEFAULT_SEARCH_TEMPLATE.into(),
            network: BrowserNetworkPreferences::web_default(),
            local_html: LocalHtmlPreferences::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkTarget {
    pub link_target: String,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl BrowserRect {
    pub fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
            && self.x >= 0.0
            && self.y >= 0.0
            && self.width >= 0.0
            && self.height >= 0.0
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// Plain-text title sanitization: strip controls, bidi overrides and bound size.
pub fn sanitize_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| {
            !ch.is_control()
                && !matches!(
                    *ch,
                    '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{200e}'
                        | '\u{200f}'
                        | '\u{061c}'
                )
        })
        .collect();
    let trimmed = cleaned.trim();
    let bounded: String = trimmed.chars().take(512).collect();
    bounded
}

/// Fallback title for a tab that has no document title yet.
pub fn title_fallback(url: Option<&str>) -> String {
    let Some(url) = url else {
        return String::new();
    };
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed
                .host_str()
                .map(|host| host.to_ascii_lowercase())
                .filter(|host| !host.is_empty())
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::{DEFAULT_ZOOM, MAX_ZOOM, MIN_ZOOM, ZOOM_LEVELS};
    use super::*;

    #[test]
    fn title_sanitizer_strips_controls_and_bidi_and_bounds_length() {
        assert_eq!(
            sanitize_title("  Hello\u{202e}world\u{0007}  "),
            "Helloworld"
        );
        let long: String = "a".repeat(800);
        assert_eq!(sanitize_title(&long).chars().count(), 512);
        assert_eq!(title_fallback(Some("https://Example.ORG/a")), "example.org");
        assert_eq!(title_fallback(None), "");
    }

    #[test]
    fn zoom_levels_stay_in_contract_bounds() {
        assert_eq!(ZOOM_LEVELS[0], MIN_ZOOM);
        assert_eq!(*ZOOM_LEVELS.last().unwrap(), MAX_ZOOM);
        assert!(ZOOM_LEVELS.contains(&DEFAULT_ZOOM));
        assert!(ZOOM_LEVELS.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
