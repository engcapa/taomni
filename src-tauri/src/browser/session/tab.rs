//! Tab and local-tab state plus checkpoint conversion helpers.

use super::new_id;
use crate::browser::checkpoint::{CheckpointGroup, CheckpointTab};
use crate::browser::local::LocalOpened;
use crate::browser::model::{
    BrowserError, DEFAULT_ZOOM, LocalPreview, LocalTabSnapshot, MAX_ZOOM, MIN_ZOOM, RestoreEntry,
    RestoreStatus, RetryTarget, TabKind, TabPhase, TabSnapshot, title_fallback,
};
use crate::browser::policy::validate_web_url;

#[derive(Debug, Clone)]
pub(crate) struct LocalTabState {
    pub path: String,
    pub name: String,
    pub read_only_reason: Option<String>,
    pub allow_scripts: bool,
    pub allow_network: bool,
    pub preview: Option<LocalPreview>,
    pub needs_open: bool,
    pub document_generation: u64,
    pub source: String,
    pub proxy_mode: Option<String>,
    /// Canonical absolute path used for same-file reuse and dedupe.
    pub canonical_path: String,
    /// Local grant file identity key; compared when reusing existing tabs.
    pub identity_key: Option<String>,
}

impl LocalTabState {
    pub fn to_snapshot(&self) -> LocalTabSnapshot {
        LocalTabSnapshot {
            path: self.path.clone(),
            name: self.name.clone(),
            read_only_reason: self.read_only_reason.clone(),
            allow_scripts: self.allow_scripts,
            allow_network: self.allow_network,
            preview: self.preview.clone(),
            needs_open: self.needs_open,
            document_generation: self.document_generation,
            source: self.source.clone(),
            proxy_mode: self.proxy_mode.clone(),
        }
    }

    pub fn apply_opened(
        &mut self,
        opened: &crate::browser::local::LocalOpened,
        canonical_path: Option<String>,
        identity_key: Option<String>,
    ) {
        let snapshot = opened.tab_snapshot();
        self.path = snapshot.path;
        self.name = snapshot.name;
        self.read_only_reason = snapshot.read_only_reason;
        self.allow_scripts = snapshot.allow_scripts;
        self.allow_network = snapshot.allow_network;
        self.preview = snapshot.preview;
        self.needs_open = false;
        self.document_generation = snapshot.document_generation;
        self.source = snapshot.source;
        self.proxy_mode = snapshot.proxy_mode;
        if let Some(canonical) = canonical_path {
            self.canonical_path = canonical;
        }
        if identity_key.is_some() {
            self.identity_key = identity_key;
        }
    }

    pub fn restored(
        path: String,
        title: &str,
        read_only_reason: Option<String>,
        source: String,
        allow_scripts: bool,
    ) -> Self {
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("index.html")
            .to_string();
        let title = if title.trim().is_empty() {
            name.clone()
        } else {
            title.to_string()
        };
        let _ = title;
        Self {
            path: path.clone(),
            name,
            read_only_reason,
            allow_scripts,
            allow_network: false,
            preview: None,
            needs_open: true,
            document_generation: 0,
            source,
            proxy_mode: None,
            canonical_path: path,
            identity_key: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TabState {
    pub id: String,
    pub kind: TabKind,
    pub pinned: bool,
    pub title: String,
    pub committed_url: Option<String>,
    pub pending_url: Option<String>,
    pub nav_id: u64,
    pub phase: TabPhase,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    pub error: Option<BrowserError>,
    pub local: Option<LocalTabState>,
    /// True only for a Core-created automatic New-tab placeholder (empty group
    /// mount, Home request or close-all replacement) that the user has not
    /// claimed. Never serialized; user-created blanks, pinned/edited blanks and
    /// blanks moved with a group keep this false.
    pub placeholder: bool,
    // Internal navigation tracking (not serialized).
    /// Method of the in-flight/last navigation; `None` means GET.
    pub nav_method: Option<String>,
    /// Whether `nav_method` was reported/issued explicitly. `false` with
    /// `nav_method == None` means the engine method is unknown, not GET.
    pub nav_method_known: bool,
    /// Method that produced `committed_url`; `None` means GET.
    pub committed_method: Option<String>,
    /// Whether `committed_method` is known (see `nav_method_known`).
    pub committed_method_known: bool,
    /// Whether the current navigation is known to have committed.
    pub nav_committed: bool,
    /// Whether history was already recorded for the current navigation.
    pub nav_history_recorded: bool,
    /// Whether a view exists for this tab in the engine (or is being created).
    pub view_ready: bool,
    /// Core-issued view/rejection generation. Bumped when a new native view or
    /// navigation is requested and when a view is quarantined/crashed, so
    /// callbacks stamped with an older generation are discarded.
    pub view_epoch: u64,
    /// Navigation generation (nav_id) that owns `view_epoch`. Repeating an
    /// idempotent load for the same navigation keeps the epoch and queued
    /// events; a new request allocates a fresh epoch.
    pub view_epoch_nav: Option<u64>,
    /// Last URL recorded to history for this tab (dedupes SPA URL updates).
    pub last_history_url: Option<String>,
    /// History entry id for the current committed page (titles update it).
    pub last_history_id: Option<String>,
}

impl TabState {
    pub fn web(
        url: Option<String>,
        title: String,
        phase: TabPhase,
        pinned: bool,
        zoom: f64,
    ) -> Self {
        Self {
            id: new_id("tab"),
            kind: TabKind::Web,
            pinned,
            title,
            committed_url: None,
            pending_url: url,
            nav_id: 0,
            phase,
            can_go_back: false,
            can_go_forward: false,
            zoom: clamp_zoom(zoom),
            error: None,
            local: None,
            placeholder: false,
            nav_method: None,
            nav_method_known: false,
            committed_method: None,
            committed_method_known: false,
            nav_committed: false,
            nav_history_recorded: false,
            view_ready: false,
            view_epoch: 0,
            view_epoch_nav: None,
            last_history_url: None,
            last_history_id: None,
        }
    }

    pub fn blank() -> Self {
        Self::web(None, String::new(), TabPhase::Blank, false, DEFAULT_ZOOM)
    }

    /// Core-created automatic New-tab placeholder for an empty group.
    pub fn placeholder() -> Self {
        let mut tab = Self::blank();
        tab.placeholder = true;
        tab
    }

    /// True only when this is still an unused Core auto-placeholder: blank,
    /// unpinned and never given a navigation target. User-created blanks and
    /// blanks moved as part of a group are not consumable.
    pub fn is_unused_placeholder(&self) -> bool {
        self.placeholder
            && self.kind == TabKind::Web
            && self.phase == TabPhase::Blank
            && !self.pinned
            && self.pending_url.is_none()
            && self.committed_url.is_none()
    }

    /// Any user claim (create, pin, navigate, transfer) makes the tab permanent.
    pub fn mark_user_owned(&mut self) {
        self.placeholder = false;
    }

    pub fn to_snapshot(&self, order: usize) -> TabSnapshot {
        TabSnapshot {
            id: self.id.clone(),
            kind: self.kind,
            order,
            pinned: self.pinned,
            title: self.title.clone(),
            committed_url: self.committed_url.clone(),
            pending_url: self.pending_url.clone(),
            nav_id: self.nav_id,
            phase: self.phase,
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            zoom: self.zoom,
            error: self.error.clone(),
            retry: self.retry_target(),
            local: self.local.as_ref().map(LocalTabState::to_snapshot),
        }
    }

    /// Next navigation generation. Every explicit navigation increments it so
    /// late results from a previous navigation can be discarded by the UI.
    pub fn begin_navigation(&mut self, method: Option<String>) {
        let known = method.is_some();
        self.begin_navigation_known(method, known);
    }

    /// Like `begin_navigation`, with an explicit known-method flag for engine
    /// events where a normalized GET (`None`) still proves the method is GET.
    pub fn begin_navigation_known(&mut self, method: Option<String>, known: bool) {
        self.nav_id = self.nav_id.saturating_add(1);
        self.nav_method_known = known;
        self.nav_method = normalize_method(method);
        self.nav_committed = false;
        self.nav_history_recorded = false;
        self.error = None;
        self.phase = TabPhase::Loading;
    }

    /// Epoch for the current navigation generation. An idempotent reload of
    /// the same navigation keeps its epoch so already queued current events
    /// are not lost; a superseding navigation allocates a fresh one.
    pub fn request_view_epoch(&mut self) -> u64 {
        if self.view_epoch_nav == Some(self.nav_id) {
            return self.view_epoch;
        }
        self.view_epoch = self.view_epoch.saturating_add(1);
        self.view_epoch_nav = Some(self.nav_id);
        self.view_epoch
    }

    /// Retire the current native view generation (rejection/crash). The next
    /// request always allocates a fresh epoch.
    pub fn retire_view_epoch(&mut self) {
        self.view_epoch = self.view_epoch.saturating_add(1);
        self.view_epoch_nav = None;
    }

    pub fn is_navigation_get(&self) -> bool {
        self.nav_method_known && is_get_method(self.nav_method.as_deref())
    }

    /// Method-aware retry target for failed/crashed pages. Only a navigation
    /// whose original method is known to be GET may be replayed as a fresh GET.
    pub fn retry_target(&self) -> Option<RetryTarget> {
        if !matches!(self.phase, TabPhase::Failed | TabPhase::Crashed) {
            return None;
        }
        let (url, method, known) = match self.pending_url.as_deref() {
            Some(pending) => (pending, self.nav_method.as_deref(), self.nav_method_known),
            None if self.phase == TabPhase::Failed => return None,
            None => (
                self.committed_url.as_deref()?,
                self.committed_method.as_deref(),
                self.committed_method_known,
            ),
        };
        let normalized = normalize_method(method.map(str::to_string));
        let replayable = known && is_get_method(normalized.as_deref());
        Some(RetryTarget {
            url: url.to_string(),
            method: if known {
                Some(normalized.unwrap_or_else(|| "GET".into()))
            } else {
                None
            },
            replayable,
        })
    }

    /// Title used for history/checkpoint when the page supplied none.
    pub fn effective_title(&self, url: Option<&str>) -> String {
        if !self.title.trim().is_empty() {
            self.title.clone()
        } else {
            url.map(|value| title_fallback(Some(value)))
                .unwrap_or_default()
        }
    }
}

pub(crate) fn clamp_zoom(zoom: f64) -> f64 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        DEFAULT_ZOOM
    }
}

pub(crate) fn is_get_method(method: Option<&str>) -> bool {
    match method {
        None => true,
        Some(value) => value.eq_ignore_ascii_case("GET"),
    }
}

pub(crate) fn normalize_method(method: Option<String>) -> Option<String> {
    match method {
        None => None,
        Some(value) if value.eq_ignore_ascii_case("GET") => None,
        Some(value) => Some(value.to_ascii_uppercase()),
    }
}

pub(crate) fn checkpoint_tab(tab: &TabState) -> Option<CheckpointTab> {
    match tab.kind {
        TabKind::Local => {
            let local = tab.local.as_ref()?;
            let path = if local.canonical_path.trim().is_empty() {
                local.path.trim().to_string()
            } else {
                local.canonical_path.trim().to_string()
            };
            if path.is_empty() {
                return Some(CheckpointTab::Unrestorable {
                    id: tab.id.clone(),
                    kind: TabKind::Local,
                    title: tab.effective_title(None),
                    reason: "missing-path".into(),
                    pinned: tab.pinned,
                    zoom: tab.zoom,
                });
            }
            Some(CheckpointTab::Local {
                id: tab.id.clone(),
                path,
                title: {
                    let title = tab.effective_title(None);
                    if title.is_empty() {
                        local.name.clone()
                    } else {
                        title
                    }
                },
                pinned: tab.pinned,
                zoom: tab.zoom,
                read_only_reason: local.read_only_reason.clone(),
                source: local.source.clone(),
            })
        }
        TabKind::Web => {
            // Never persist a sensitive URL even when the method is unknown;
            // the URL reason takes precedence over the replay-method reason.
            if tab
                .pending_url
                .as_deref()
                .is_some_and(|url| validate_web_url(url).is_err())
                || tab
                    .committed_url
                    .as_deref()
                    .is_some_and(|url| validate_web_url(url).is_err())
            {
                return Some(unrestorable_web(tab, "sensitive-url"));
            }
            let current_get = tab.is_navigation_get();
            let committed_get =
                tab.committed_method_known && is_get_method(tab.committed_method.as_deref());
            let bad_reason = |method: Option<&str>| -> &'static str {
                match method {
                    Some(value) if value.eq_ignore_ascii_case("POST") => "method-post",
                    Some(_) => "non-get",
                    None => "non-get",
                }
            };
            // A navigation in flight (or a deferred restored target) wins over
            // the previous committed page when it is itself a safe GET.
            if !tab.nav_committed {
                if let Some(pending) = tab.pending_url.as_deref() {
                    if current_get {
                        return Some(web_entry(tab, pending));
                    }
                    if let Some(committed) = tab.committed_url.as_deref() {
                        if committed_get {
                            return Some(web_entry(tab, committed));
                        }
                    }
                    return Some(unrestorable_web(tab, bad_reason(tab.nav_method.as_deref())));
                }
            }
            if let Some(committed) = tab.committed_url.as_deref() {
                if committed_get {
                    return Some(web_entry(tab, committed));
                }
                return Some(unrestorable_web(
                    tab,
                    bad_reason(tab.committed_method.as_deref()),
                ));
            }
            if let Some(pending) = tab.pending_url.as_deref() {
                if current_get {
                    return Some(web_entry(tab, pending));
                }
                return Some(unrestorable_web(tab, bad_reason(tab.nav_method.as_deref())));
            }
            None
        }
    }
}

fn web_entry(tab: &TabState, url: &str) -> CheckpointTab {
    match validate_web_url(url) {
        Ok(parsed) => CheckpointTab::Web {
            id: tab.id.clone(),
            url: parsed.to_string(),
            title: {
                let title = tab.effective_title(Some(&parsed.to_string()));
                if title.is_empty() {
                    title_fallback(Some(&parsed.to_string()))
                } else {
                    title
                }
            },
            pinned: tab.pinned,
            zoom: tab.zoom,
        },
        Err(_) => unrestorable_web(tab, "sensitive-url"),
    }
}

fn unrestorable_web(tab: &TabState, reason: &str) -> CheckpointTab {
    let title = tab.effective_title(tab.committed_url.as_deref().or(tab.pending_url.as_deref()));
    CheckpointTab::Unrestorable {
        id: tab.id.clone(),
        kind: TabKind::Web,
        title: if title.is_empty() {
            "page".into()
        } else {
            title
        },
        reason: reason.into(),
        pinned: tab.pinned,
        zoom: tab.zoom,
    }
}

/// Normalize a checkout entry list from checkpoint types back into restore
/// entries for the pending set (used by tests and the recovery path).
pub(crate) fn restore_entries_from_checkpoint(groups: &[CheckpointGroup]) -> Vec<RestoreEntry> {
    let mut entries = Vec::new();
    for group in groups {
        for tab in &group.tabs {
            match tab {
                CheckpointTab::Web {
                    id,
                    url,
                    title,
                    pinned,
                    zoom,
                } => entries.push(RestoreEntry {
                    id: id.clone(),
                    kind: TabKind::Web,
                    title: title.clone(),
                    url: Some(url.clone()),
                    path: None,
                    pinned: *pinned,
                    zoom: clamp_zoom(*zoom),
                    status: RestoreStatus::Restorable,
                    reason: None,
                    read_only_reason: None,
                    source: None,
                }),
                CheckpointTab::Local {
                    id,
                    path,
                    title,
                    pinned,
                    zoom,
                    read_only_reason,
                    source,
                } => entries.push(RestoreEntry {
                    id: id.clone(),
                    kind: TabKind::Local,
                    title: title.clone(),
                    url: None,
                    path: Some(path.clone()),
                    pinned: *pinned,
                    zoom: clamp_zoom(*zoom),
                    status: RestoreStatus::Restorable,
                    reason: None,
                    read_only_reason: read_only_reason.clone(),
                    source: Some(source.clone()),
                }),
                CheckpointTab::Unrestorable {
                    id,
                    kind,
                    title,
                    reason,
                    pinned,
                    zoom,
                } => entries.push(RestoreEntry {
                    id: id.clone(),
                    kind: *kind,
                    title: title.clone(),
                    url: None,
                    path: None,
                    pinned: *pinned,
                    zoom: clamp_zoom(*zoom),
                    status: RestoreStatus::Unrestorable,
                    reason: Some(reason.clone()),
                    read_only_reason: None,
                    source: None,
                }),
            }
        }
    }
    entries
}
