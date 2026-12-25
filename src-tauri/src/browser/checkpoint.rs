//! Versioned session checkpoints and the pending restore set (design §8.1).
//!
//! The working checkpoint uses the frozen schema
//! `{schema,generation,cleanExit,groups:[{id,activeId,tabs:[{id,url,title,pinned,zoom}]}],lastGroupId}`
//! and stores only restorable committed HTTP(S) GET entries. Local HTML tabs and
//! unrestorable entries (POST, sensitive, uncommitted) are recorded in a
//! separate encrypted extras column so they never enter the web GET session.
//!
//! At startup one working generation is consumed into the pending restore set;
//! at most one pending set and one working set are kept. Restoring never
//! issues network requests itself — the session layer loads at most the last
//! active page after the user explicitly confirms.

use super::model::{
    BrowserError, CHECKPOINT_SCHEMA, NoticeDelta, RestoreEntry, RestoreStatus, TabKind,
    sanitize_title, title_fallback,
};
use super::policy::validate_web_url;
use serde::{Deserialize, Serialize};

const CTX_WORKING: &str = "checkpoint.working";
const CTX_EXTRAS: &str = "checkpoint.extras";
const CTX_PENDING: &str = "checkpoint.pending";

#[cfg(test)]
pub(crate) mod faults;
mod io;
mod txn;
pub(crate) use io::PendingLookup;
pub(crate) use txn::{PendingDeleteOutcome, RestoreCommitOutcome};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WebCheckpointTab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub zoom: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WebCheckpointGroup {
    pub id: String,
    #[serde(default)]
    pub active_id: Option<String>,
    #[serde(default)]
    pub tabs: Vec<WebCheckpointTab>,
}

/// Frozen checkpoint payload shape (design §8.1).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WebCheckpoint {
    pub schema: u32,
    pub generation: u64,
    pub clean_exit: bool,
    #[serde(default)]
    pub groups: Vec<WebCheckpointGroup>,
    #[serde(default)]
    pub last_group_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalCheckpointTab {
    pub id: String,
    pub path: String,
    pub title: String,
    pub pinned: bool,
    pub zoom: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    pub source: String,
    pub group_id: String,
    pub order: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnrestorableCheckpointTab {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub pinned: bool,
    pub zoom: f64,
    pub reason: String,
    pub group_id: String,
    pub order: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WebOrder {
    pub id: String,
    pub order: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointExtras {
    #[serde(default)]
    pub local_tabs: Vec<LocalCheckpointTab>,
    #[serde(default)]
    pub unrestorable: Vec<UnrestorableCheckpointTab>,
    #[serde(default)]
    pub web_orders: Vec<WebOrder>,
    #[serde(default)]
    pub active_tab_id: Option<String>,
}

/// Input model built by the session layer for one working-set generation.
#[derive(Debug, Clone)]
pub enum CheckpointTab {
    Web {
        id: String,
        url: String,
        title: String,
        pinned: bool,
        zoom: f64,
    },
    Local {
        id: String,
        path: String,
        title: String,
        pinned: bool,
        zoom: f64,
        read_only_reason: Option<String>,
        source: String,
    },
    Unrestorable {
        id: String,
        kind: TabKind,
        title: String,
        reason: String,
        pinned: bool,
        zoom: f64,
    },
}

#[derive(Debug, Clone)]
pub struct CheckpointGroup {
    pub id: String,
    pub active_id: Option<String>,
    pub tabs: Vec<CheckpointTab>,
}

#[derive(Debug, Clone)]
pub struct WorkingCheckpoint {
    pub generation: u64,
    pub clean_exit: bool,
    pub groups: Vec<CheckpointGroup>,
    pub last_group_id: Option<String>,
    pub active_tab_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SaveWorkingOutcome {
    Saved,
    /// Key unavailable during a clean exit: sensitive fields were not written in
    /// clear. An existing earlier checkpoint was left untouched, or a degraded
    /// marker row was stored so the next launch can explain why nothing is
    /// restorable.
    Degraded {
        reason: String,
    },
    /// A newer schema checkpoint exists; never overwrite it with this version.
    PreservedNewerSchema,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingData {
    pub schema: u32,
    pub generation: u64,
    pub entries: Vec<RestoreEntry>,
    #[serde(default)]
    pub last_active_id: Option<String>,
}

impl PendingData {
    pub fn new(
        generation: u64,
        entries: Vec<RestoreEntry>,
        last_active_id: Option<String>,
    ) -> Self {
        Self {
            schema: CHECKPOINT_SCHEMA,
            generation,
            entries,
            last_active_id,
        }
    }

    pub fn restorable_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.status == RestoreStatus::Restorable)
            .count()
    }
}

#[derive(Debug)]
pub struct StartupRestore {
    pub pending: Option<PendingData>,
    pub working_generation: u64,
    pub notices: Vec<NoticeDelta>,
}

fn storage(detail: &str) -> BrowserError {
    BrowserError::storage(detail)
}

fn notice(code: &str, detail: &str, action: Option<&str>) -> NoticeDelta {
    NoticeDelta {
        tab_id: None,
        code: code.into(),
        detail_id: Some(detail.into()),
        action: action.map(str::to_string),
        url: None,
    }
}

fn key_problem(error: &BrowserError) -> bool {
    matches!(
        error.detail_id.as_deref(),
        Some("key-unavailable") | Some("key-permissions")
    )
}

fn tab_title(title: &str, fallback: &str) -> String {
    let cleaned = sanitize_title(title);
    if cleaned.is_empty() {
        let from_url = title_fallback(Some(fallback));
        if from_url.is_empty() {
            "page".into()
        } else {
            from_url
        }
    } else {
        cleaned
    }
}

fn build_working_payload(checkpoint: &WorkingCheckpoint) -> (WebCheckpoint, CheckpointExtras) {
    let mut groups = Vec::new();
    let mut extras = CheckpointExtras {
        active_tab_id: checkpoint.active_tab_id.clone(),
        ..CheckpointExtras::default()
    };
    for group in &checkpoint.groups {
        let mut web_tabs = Vec::new();
        let mut active_web = None;
        for (order, tab) in group.tabs.iter().enumerate() {
            match tab {
                CheckpointTab::Web {
                    id,
                    url,
                    title,
                    pinned,
                    zoom,
                } => {
                    if group.active_id.as_deref() == Some(id) {
                        active_web = Some(id.clone());
                    }
                    extras.web_orders.push(WebOrder {
                        id: id.clone(),
                        order,
                    });
                    web_tabs.push(WebCheckpointTab {
                        id: id.clone(),
                        url: url.clone(),
                        title: title.clone(),
                        pinned: *pinned,
                        zoom: *zoom,
                    });
                }
                CheckpointTab::Local {
                    id,
                    path,
                    title,
                    pinned,
                    zoom,
                    read_only_reason,
                    source,
                } => {
                    extras.local_tabs.push(LocalCheckpointTab {
                        id: id.clone(),
                        path: path.clone(),
                        title: title.clone(),
                        pinned: *pinned,
                        zoom: *zoom,
                        read_only_reason: read_only_reason.clone(),
                        source: source.clone(),
                        group_id: group.id.clone(),
                        order,
                    });
                }
                CheckpointTab::Unrestorable {
                    id,
                    kind,
                    title,
                    reason,
                    pinned,
                    zoom,
                } => {
                    extras.unrestorable.push(UnrestorableCheckpointTab {
                        id: id.clone(),
                        kind: match kind {
                            TabKind::Web => "web".into(),
                            TabKind::Local => "local".into(),
                        },
                        title: title.clone(),
                        pinned: *pinned,
                        zoom: *zoom,
                        reason: reason.clone(),
                        group_id: group.id.clone(),
                        order,
                    });
                }
            }
        }
        groups.push(WebCheckpointGroup {
            id: group.id.clone(),
            active_id: active_web,
            tabs: web_tabs,
        });
    }
    (
        WebCheckpoint {
            schema: CHECKPOINT_SCHEMA,
            generation: checkpoint.generation,
            clean_exit: checkpoint.clean_exit,
            groups,
            last_group_id: checkpoint.last_group_id.clone(),
        },
        extras,
    )
}

fn entries_from_working(payload: &WebCheckpoint, extras: &CheckpointExtras) -> PendingData {
    let mut group_order: Vec<String> = payload
        .groups
        .iter()
        .map(|group| group.id.clone())
        .collect();
    for local in &extras.local_tabs {
        if !group_order.contains(&local.group_id) {
            group_order.push(local.group_id.clone());
        }
    }
    for bad in &extras.unrestorable {
        if !group_order.contains(&bad.group_id) {
            group_order.push(bad.group_id.clone());
        }
    }
    let order_of = |id: &str, fallback: usize| -> usize {
        extras
            .web_orders
            .iter()
            .find(|order| order.id == id)
            .map(|order| order.order)
            .unwrap_or(fallback)
    };
    let mut entries: Vec<RestoreEntry> = Vec::new();
    for group_id in &group_order {
        let mut group_entries: Vec<(usize, u8, RestoreEntry)> = Vec::new();
        if let Some(group) = payload.groups.iter().find(|group| &group.id == group_id) {
            for (index, tab) in group.tabs.iter().enumerate() {
                let order = order_of(&tab.id, index);
                let title = tab_title(&tab.title, &tab.url);
                match validate_web_url(&tab.url) {
                    Ok(parsed) => group_entries.push((
                        order,
                        0,
                        RestoreEntry {
                            id: tab.id.clone(),
                            kind: TabKind::Web,
                            title,
                            url: Some(parsed.to_string()),
                            path: None,
                            pinned: tab.pinned,
                            zoom: clamp_zoom(tab.zoom),
                            status: RestoreStatus::Restorable,
                            reason: None,
                            read_only_reason: None,
                            source: None,
                        },
                    )),
                    Err(_) => group_entries.push((
                        order,
                        2,
                        RestoreEntry {
                            id: tab.id.clone(),
                            kind: TabKind::Web,
                            title,
                            url: None,
                            path: None,
                            pinned: tab.pinned,
                            zoom: clamp_zoom(tab.zoom),
                            status: RestoreStatus::Unrestorable,
                            reason: Some("sensitive-url".into()),
                            read_only_reason: None,
                            source: None,
                        },
                    )),
                }
            }
        }
        for local in extras
            .local_tabs
            .iter()
            .filter(|local| &local.group_id == group_id)
        {
            let title = tab_title(&local.title, &local.path);
            let restorable = !local.path.trim().is_empty();
            group_entries.push((
                local.order,
                1,
                RestoreEntry {
                    id: local.id.clone(),
                    kind: TabKind::Local,
                    title,
                    url: None,
                    path: restorable.then(|| local.path.clone()),
                    pinned: local.pinned,
                    zoom: clamp_zoom(local.zoom),
                    status: if restorable {
                        RestoreStatus::Restorable
                    } else {
                        RestoreStatus::Unrestorable
                    },
                    reason: (!restorable).then(|| "missing-path".into()),
                    read_only_reason: local.read_only_reason.clone(),
                    source: Some(local.source.clone()),
                },
            ));
        }
        for bad in extras
            .unrestorable
            .iter()
            .filter(|bad| &bad.group_id == group_id)
        {
            group_entries.push((
                bad.order,
                2,
                RestoreEntry {
                    id: bad.id.clone(),
                    kind: if bad.kind == "local" {
                        TabKind::Local
                    } else {
                        TabKind::Web
                    },
                    title: tab_title(&bad.title, ""),
                    url: None,
                    path: None,
                    pinned: bad.pinned,
                    zoom: clamp_zoom(bad.zoom),
                    status: RestoreStatus::Unrestorable,
                    reason: Some(bad.reason.clone()),
                    read_only_reason: None,
                    source: None,
                },
            ));
        }
        group_entries.sort_by_key(|(order, priority, _)| (*order, *priority));
        entries.extend(group_entries.into_iter().map(|(_, _, entry)| entry));
    }
    let last_active_id = extras
        .active_tab_id
        .clone()
        .filter(|id| entries.iter().any(|entry| &entry.id == id))
        .or_else(|| {
            payload
                .last_group_id
                .as_ref()
                .and_then(|group_id| payload.groups.iter().find(|group| &group.id == group_id))
                .and_then(|group| group.active_id.clone())
                .filter(|id| entries.iter().any(|entry| &entry.id == id))
        })
        .or_else(|| {
            entries
                .iter()
                .find(|entry| entry.status == RestoreStatus::Restorable)
                .map(|entry| entry.id.clone())
        });
    PendingData::new(payload.generation, entries, last_active_id)
}

fn clamp_zoom(zoom: f64) -> f64 {
    if zoom.is_finite() {
        zoom.clamp(super::model::MIN_ZOOM, super::model::MAX_ZOOM)
    } else {
        super::model::DEFAULT_ZOOM
    }
}

fn entry_dedupe_key(entry: &RestoreEntry) -> Option<String> {
    match entry.kind {
        TabKind::Web => entry
            .url
            .as_deref()
            .and_then(|url| validate_web_url(url).ok())
            .map(|url| format!("web:{}", url)),
        TabKind::Local => entry
            .path
            .as_deref()
            .map(|path| format!("local:{}", path.trim())),
    }
}

/// Merge the previous pending set into the freshly consumed working generation.
/// The fresh (more recent) entries come first and win; older entries are kept
/// unless the same page ID or the same canonical target is already present.
fn merge_pending(existing: Option<PendingData>, fresh: PendingData) -> PendingData {
    let mut entries = fresh.entries.clone();
    let mut seen_ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    let mut seen_keys: Vec<String> = entries.iter().filter_map(entry_dedupe_key).collect();
    let mut generation = fresh.generation;
    let mut last_active_id = fresh.last_active_id.clone();
    if let Some(existing) = existing {
        generation = generation.max(existing.generation).saturating_add(1);
        for entry in existing.entries {
            if seen_ids.contains(&entry.id) {
                continue;
            }
            if let Some(key) = entry_dedupe_key(&entry) {
                if seen_keys.contains(&key) {
                    continue;
                }
                seen_keys.push(key);
            }
            if entry.status == RestoreStatus::Restorable
                && last_active_id.is_none()
                && !last_active_id.as_ref().is_some_and(|id| id == &entry.id)
            {
                // Keep the fresh active page unless it was deduped away below.
            }
            seen_ids.push(entry.id.clone());
            entries.push(entry);
        }
        if last_active_id
            .as_ref()
            .is_some_and(|id| !entries.iter().any(|entry| &entry.id == id))
        {
            last_active_id = existing.last_active_id.clone();
        }
    }
    if last_active_id
        .as_ref()
        .is_some_and(|id| !entries.iter().any(|entry| &entry.id == id))
    {
        last_active_id = entries
            .iter()
            .find(|entry| entry.status == RestoreStatus::Restorable)
            .map(|entry| entry.id.clone());
    }
    PendingData::new(generation, entries, last_active_id)
}

#[cfg(test)]
mod tests;
