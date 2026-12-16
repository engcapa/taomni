//! Explicit session restore, defer and discard (design §8.1, contract §1).
//!
//! Pending entries are merged into the caller's current group on explicit
//! `session.restore`: existing pages are preserved, duplicates by page ID or
//! canonical target are dropped, and only the globally last active page is
//! loaded; other pages stay `deferred` and local files stay `needsOpen`.

use super::checkpoint::PendingData;
use super::model::*;
use super::policy::{validate_web_url, validate_web_url as _validate};
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{ActionCtx, stale};
use super::session_tabs::load_tab_view;
use std::sync::Arc;
use tauri::AppHandle;

fn canonical_web(url: &str) -> Option<String> {
    validate_web_url(url).ok().map(|parsed| parsed.to_string())
}

impl BrowserService {
    pub(crate) fn act_session_restore(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        generation: Option<u64>,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let Some(pending) = inner.pending.clone() else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "restored": 0, "stale": true, "reason": "no-pending" }),
            ));
        };
        if let Some(requested) = generation {
            if requested != pending.generation {
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "restored": 0,
                        "stale": true,
                        "reason": "generation",
                        "generation": pending.generation,
                    }),
                ));
            }
        }
        // Consume the pending set and clear the persistent entry first so a
        // repeated click can never restore twice.
        inner.pending = None;
        inner.prompt_dismissed = false;
        if let Some(history) = inner.history.as_mut() {
            history.clear_pending()?;
        }
        let summary = self.merge_restored(
            inner,
            app,
            &ctx.group_id,
            &pending.entries,
            pending.last_active_id.as_deref(),
            true,
        );
        inner.session.bump();
        let window = ctx.window.clone();
        self.push_snapshot(inner, &window);
        self.persist_checkpoint(inner, &window);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "restored": summary.added,
                "generation": pending.generation,
                "activeTabId": summary.active_tab_id,
                "ok": summary.load_ok,
                "skipped": summary.skipped,
            }),
        ))
    }

    pub(crate) fn act_session_defer(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        if inner.pending.is_none() {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "deferred": false }),
            ));
        }
        inner.prompt_dismissed = true;
        inner.session.bump();
        self.push_snapshots_for_leases(inner);
        let _ = ctx;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "deferred": true }),
        ))
    }

    pub(crate) fn act_session_discard(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let Some(pending) = inner.pending.take() else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "discarded": false }),
            ));
        };
        inner.prompt_dismissed = false;
        if let Some(history) = inner.history.as_mut() {
            history.clear_pending()?;
        }
        inner.session.bump();
        self.push_snapshots_for_leases(inner);
        let _ = ctx;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "discarded": true, "generation": pending.generation }),
        ))
    }

    /// Merge restored entries into `group_id`. Existing tabs are kept; duplicate
    /// targets are skipped; only the last active web page is loaded.
    pub(crate) fn merge_restored(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        group_id: &str,
        entries: &[RestoreEntry],
        last_active_id: Option<&str>,
        allow_scripts: bool,
    ) -> RestoreSummary {
        let mut summary = RestoreSummary::default();
        // Existing canonical targets so restore never duplicates open pages.
        let mut existing_web: Vec<String> = Vec::new();
        let mut existing_local: Vec<String> = Vec::new();
        let mut existing_ids: Vec<String> = Vec::new();
        for group in &inner.session.groups {
            for tab in &group.tabs {
                existing_ids.push(tab.id.clone());
                match tab.kind {
                    TabKind::Web => {
                        if let Some(url) = tab
                            .committed_url
                            .as_deref()
                            .or(tab.pending_url.as_deref())
                        {
                            if let Some(canonical) = canonical_web(url) {
                                existing_web.push(canonical);
                            }
                        }
                    }
                    TabKind::Local => {
                        if let Some(local) = tab.local.as_ref() {
                            existing_local.push(local.canonical_path.clone());
                        }
                    }
                }
            }
        }
        let Some(group) = inner.session.group(group_id) else {
            return summary;
        };
        let has_restorable = entries
            .iter()
            .any(|entry| entry.status == RestoreStatus::Restorable);
        if has_restorable {
            // The placeholder new-tab page shown before a manual restore is
            // replaced by the restored group; pages the user actually opened
            // before restoring are kept.
            if let Some(group) = inner.session.group_mut(group_id) {
                group
                    .tabs
                    .retain(|tab| !(tab.kind == TabKind::Web && tab.phase == TabPhase::Blank));
                if let Some(active) = group.active_tab_id.clone() {
                    if !group.tabs.iter().any(|tab| tab.id == active) {
                        group.active_tab_id = None;
                    }
                }
            }
        } else if inner.session.group(group_id).is_some_and(|group| group.tabs.is_empty()) {
            // Ensure the target group always has a page if nothing is restored.
            let mut blank = TabState::blank();
            blank.id = new_id("tab");
            let group = inner.session.group_mut(group_id).expect("group exists");
            group.active_tab_id = Some(blank.id.clone());
            group.tabs.push(blank);
        }
        let mut created: Vec<(String, bool)> = Vec::new(); // (tab_id, is_web)
        let mut active_from_restore: Option<String> = None;
        let mut chosen_active_id: Option<String> = None;

        for entry in entries {
            if entry.status != RestoreStatus::Restorable {
                summary.skipped += 1;
                continue;
            }
            let is_active_entry = last_active_id == Some(entry.id.as_str());
            match entry.kind {
                TabKind::Web => {
                    let Some(url) = entry.url.as_deref().and_then(canonical_web) else {
                        summary.skipped += 1;
                        continue;
                    };
                    if let Some(existing) = existing_web.iter().find(|existing| **existing == url) {
                        let _ = existing;
                        // Find the existing tab to honour the global active page.
                        if is_active_entry {
                            if let Some(active_id) = inner
                                .session
                                .groups
                                .iter()
                                .flat_map(|group| group.tabs.iter())
                                .find(|tab| {
                                    tab.kind == TabKind::Web
                                        && tab
                                            .committed_url
                                            .as_deref()
                                            .or(tab.pending_url.as_deref())
                                            .and_then(canonical_web)
                                            .as_deref()
                                            == Some(url.as_str())
                                })
                                .map(|tab| tab.id.clone())
                            {
                                active_from_restore = Some(active_id);
                            }
                        }
                        summary.skipped += 1;
                        continue;
                    }
                    let mut tab = TabState::web(
                        Some(url.clone()),
                        sanitize_entry_title(&entry.title, &url),
                        TabPhase::Deferred,
                        entry.pinned,
                        clamp_zoom(entry.zoom),
                    );
                    tab.id = if entry.id.is_empty() || existing_ids.contains(&entry.id) {
                        new_id("tab")
                    } else {
                        entry.id.clone()
                    };
                    tab.local = None;
                    tab.nav_method = None;
                    tab.nav_committed = false;
                    let tab_id = tab.id.clone();
                    existing_web.push(url);
                    existing_ids.push(tab_id.clone());
                    {
                        let group = inner.session.group_mut(group_id).expect("group exists");
                        group.tabs.push(tab);
                    }
                    created.push((tab_id.clone(), true));
                    if is_active_entry {
                        active_from_restore = Some(tab_id);
                    }
                }
                TabKind::Local => {
                    let Some(path) = entry
                        .path
                        .as_deref()
                        .map(str::trim)
                        .filter(|path| !path.is_empty())
                    else {
                        summary.skipped += 1;
                        continue;
                    };
                    if existing_local.iter().any(|existing| existing == path) {
                        if is_active_entry {
                            if let Some(active_id) = inner
                                .session
                                .groups
                                .iter()
                                .flat_map(|group| group.tabs.iter())
                                .find(|tab| {
                                    tab.local
                                        .as_ref()
                                        .is_some_and(|local| local.canonical_path == path)
                                })
                                .map(|tab| tab.id.clone())
                            {
                                active_from_restore = Some(active_id);
                            }
                        }
                        summary.skipped += 1;
                        continue;
                    }
                    let title = if entry.title.trim().is_empty() {
                        path.rsplit(['/', '\\'])
                            .next()
                            .unwrap_or("index.html")
                            .to_string()
                    } else {
                        entry.title.clone()
                    };
                    let mut tab = TabState::web(None, title, TabPhase::Deferred, entry.pinned, clamp_zoom(entry.zoom));
                    tab.id = if entry.id.is_empty() || existing_ids.contains(&entry.id) {
                        new_id("tab")
                    } else {
                        entry.id.clone()
                    };
                    tab.kind = TabKind::Local;
                    let source = entry
                        .source
                        .clone()
                        .unwrap_or_else(|| "local".to_string());
                    tab.local = Some(LocalTabState::restored(
                        path.to_string(),
                        &entry.title,
                        entry.read_only_reason.clone(),
                        source,
                        allow_scripts,
                    ));
                    let tab_id = tab.id.clone();
                    existing_local.push(path.to_string());
                    existing_ids.push(tab_id.clone());
                    {
                        let group = inner.session.group_mut(group_id).expect("group exists");
                        group.tabs.push(tab);
                    }
                    created.push((tab_id.clone(), false));
                    if is_active_entry {
                        active_from_restore = Some(tab_id);
                    }
                    // Local files are not loaded automatically.
                }
            }
        }

        // Active page: the global last active page when restored/kept, else the
        // last restored tab, else keep the existing selection.
        if let Some(active) = active_from_restore {
            chosen_active_id = Some(active);
        }
        if chosen_active_id.is_none() {
            if let Some((tab_id, _)) = created.last() {
                chosen_active_id = Some(tab_id.clone());
            }
        }
        if let Some(active) = chosen_active_id.clone() {
            if let Some(group) = inner.session.group_mut(group_id) {
                group.active_tab_id = Some(active.clone());
            }
            inner
                .session
                .touch_active(group_id, Some(active.clone()));
            summary.active_tab_id = Some(active);
        }
        summary.added = created.len();
        if inner
            .session
            .group(group_id)
            .is_some_and(|group| group.tabs.is_empty())
        {
            let mut blank = TabState::blank();
            blank.id = new_id("tab");
            if let Some(group) = inner.session.group_mut(group_id) {
                group.active_tab_id = Some(blank.id.clone());
                group.tabs.push(blank);
            }
        }
        // Load at most the active web tab; all other restored pages stay deferred.
        let active_web = summary.active_tab_id.clone().filter(|id| {
            created
                .iter()
                .any(|(tab_id, is_web)| tab_id == id && *is_web)
        });
        let mut load_ok = true;
        if let Some(tab_id) = active_web {
            if let Some(tab) = inner.session.tab_mut(&tab_id) {
                tab.nav_id = 1;
                tab.phase = TabPhase::Loading;
                tab.pending_url = tab.pending_url.clone();
            }
            load_ok = load_tab_view(inner, app, &tab_id);
            summary.load_ok = load_ok;
        } else {
            summary.load_ok = true;
        }
        if let Some(active) = summary.active_tab_id.as_deref() {
            super::session_tabs::sync_visible_tab(inner, &ctx_window(inner, group_id), group_id, Some(active));
        }
        summary
    }

    /// Turn tabs from an unexpectedly destroyed window into a recovery pending
    /// set and surface the restore card in the main window (design §4.2/§8.1).
    pub(crate) fn recover_tabs(
        self: &Arc<Self>,
        inner: &mut Inner,
        entries: Vec<RestoreEntry>,
        last_active_id: Option<String>,
    ) {
        if entries.is_empty() {
            return;
        }
        let fresh = PendingData::new(0, entries, last_active_id);
        let merged = match inner.pending.take() {
            Some(existing) if !fresh.entries.is_empty() => merge_recovered(existing, fresh),
            _ => fresh,
        };
        let merged = PendingData::new(
            merged
                .generation
                .max(inner.working_generation)
                .saturating_add(1),
            merged.entries,
            merged.last_active_id,
        );
        if let Some(history) = inner.history.as_mut() {
            if let Err(error) = history.save_pending(&merged) {
                let detail = error
                    .detail_id
                    .clone()
                    .unwrap_or_else(|| "checkpoint-write".into());
                self.push_notice(inner, MAIN_WINDOW, None, "STORAGE_FAILED", Some(&detail), Some("retry"), None);
            }
        }
        inner.pending = Some(merged);
        inner.prompt_dismissed = false;
        // Main window shows the recovery card; create a blank browser group if
        // the main window has never opened the browser.
        let existing_main = inner.session.main_group().map(|group| group.id.clone());
        let main_group_id = match existing_main {
            Some(id) => id,
            None => {
                let id = new_id("grp");
                let seq = inner.session.next_seq();
                let mut tab = TabState::blank();
                tab.id = new_id("tab");
                let tab_id = tab.id.clone();
                inner.session.groups.push(GroupState {
                    id: id.clone(),
                    window_label: MAIN_WINDOW.into(),
                    kind: GroupKind::Main,
                    active_tab_id: Some(tab_id.clone()),
                    tabs: vec![tab],
                    created_seq: seq,
                    layout: None,
                });
                inner.session.touch_active(&id, Some(tab_id));
                id
            }
        };
        inner.session.bump();
        let window = MAIN_WINDOW.to_string();
        self.push_snapshot(inner, &window);
        self.push_open_request(
            inner,
            &window,
            OpenRequestEvent {
                operation_id: new_id("op"),
                group_id: main_group_id,
                resource: OpenResource::Home,
                mode: "open".into(),
            },
        );
        self.push_snapshot(inner, &window);
        self.persist_checkpoint(inner, &window);
    }
}

#[derive(Debug, Default)]
pub(crate) struct RestoreSummary {
    pub added: usize,
    pub skipped: usize,
    pub active_tab_id: Option<String>,
    pub load_ok: bool,
}

fn sanitize_entry_title(title: &str, url: &str) -> String {
    let cleaned = model_sanitize(title);
    if cleaned.is_empty() {
        title_fallback(Some(url))
    } else {
        cleaned
    }
}

fn model_sanitize(raw: &str) -> String {
    super::model::sanitize_title(raw)
}

fn ctx_window(inner: &Inner, group_id: &str) -> String {
    inner
        .session
        .group(group_id)
        .map(|group| group.window_label.clone())
        .unwrap_or_else(|| MAIN_WINDOW.to_string())
}

/// Merge a recovery set into an existing pending set: fresh entries win and
/// duplicates by ID or canonical target are dropped.
fn merge_recovered(existing: PendingData, fresh: PendingData) -> PendingData {
    let mut entries = fresh.entries;
    let mut seen_ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    for entry in existing.entries {
        if seen_ids.contains(&entry.id) {
            continue;
        }
        seen_ids.push(entry.id.clone());
        entries.push(entry);
    }
    let last_active_id = fresh
        .last_active_id
        .filter(|id| entries.iter().any(|entry| &entry.id == id))
        .or_else(|| existing.last_active_id.filter(|id| entries.iter().any(|entry| &entry.id == id)));
    PendingData::new(
        fresh.generation.max(existing.generation).saturating_add(1),
        entries,
        last_active_id,
    )
}
