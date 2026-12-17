//! Explicit session restore, defer and discard (design §8.1, contract §1).
//!
//! Pending entries are merged into the caller's current group on explicit
//! `session.restore`: existing pages are preserved, duplicates by page ID or
//! canonical target are dropped, and only the globally last active page is
//! loaded; other pages stay `deferred` and local files stay `needsOpen`.
//!
//! Restore is transactional and split into two phases:
//! 1. assemble the post-restore session and working checkpoint in independent
//!    temporary structures and commit (working write + matching pending delete)
//!    in one SQLite transaction; if the working row cannot be safely replaced
//!    (newer schema, unconsumed generation or unavailable key) both rows stay
//!    untouched and a retryable version-conflict result is returned;
//! 2. only after commit replace in-memory state and schedule the active-only
//!    native load, so a failed transaction never touches the live session or
//!    starts network requests.

use super::checkpoint::{PendingData, PendingDeleteOutcome, RestoreCommitOutcome};
use super::model::*;
use super::policy::validate_web_url;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::ActionCtx;
use super::session_tabs::load_tab_view;
use std::sync::Arc;
use tauri::AppHandle;

#[cfg(test)]
thread_local! {
    static RESTORE_LOAD_ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test observation: how many native load attempts the restore path scheduled
/// on this test thread. Used to prove no load is scheduled before commit.
#[cfg(test)]
pub(crate) fn restore_load_attempts() -> usize {
    RESTORE_LOAD_ATTEMPTS.with(|count| count.get())
}

#[cfg(test)]
pub(crate) fn reset_restore_load_attempts() {
    RESTORE_LOAD_ATTEMPTS.with(|count| count.set(0));
}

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
        if inner.session.group(&ctx.group_id).is_none() {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "restored": 0, "stale": true, "reason": "group" }),
            ));
        }

        // Assemble the post-restore group in independent temporary state; no
        // native views or live session fields are touched before the
        // transaction commits.
        let assembly = assemble_restored(
            &inner.session,
            &ctx.group_id,
            &pending.entries,
            pending.last_active_id.as_deref(),
            true,
        );
        let working_generation = inner.working_generation.saturating_add(1);
        let checkpoint = {
            let mut view = SessionState::new();
            view.groups = inner.session.groups.clone();
            if let Some(group) = assembly.group.as_ref() {
                if let Some(slot) = view.groups.iter_mut().find(|slot| slot.id == ctx.group_id) {
                    *slot = group.clone();
                }
            }
            view.last_active_group = inner.session.last_active_group.clone();
            view.last_active_tab = inner.session.last_active_tab.clone();
            if let Some(active) = assembly.summary.active_tab_id.clone() {
                view.touch_active(&ctx.group_id, Some(active));
            }
            view.build_working_checkpoint(working_generation, false)
        };
        let outcome = {
            let Some(history) = inner.history.as_mut() else {
                return Err(BrowserError::storage("history-unavailable"));
            };
            history.commit_restore(&checkpoint, pending.generation)?
        };
        match outcome {
            RestoreCommitOutcome::Committed => {}
            RestoreCommitOutcome::StalePending => {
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
            RestoreCommitOutcome::Retryable { reason } => {
                // The working row cannot be safely replaced: keep the pending
                // row, the in-memory prompt and every live page untouched, and
                // dispatch no native load. The user may retry once the working
                // checkpoint is read/writable again.
                self.push_notice(
                    inner,
                    &ctx.window,
                    None,
                    "STORAGE_FAILED",
                    Some(reason),
                    Some("retry"),
                    None,
                );
                let version_conflict = matches!(
                    reason,
                    "checkpoint-schema" | "checkpoint-unconsumed" | "checkpoint-stale"
                );
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "restored": 0,
                        "stale": false,
                        "retryable": true,
                        "versionConflict": version_conflict,
                        "reason": if version_conflict { "version-conflict" } else { "retryable" },
                        "detail": reason,
                        "generation": pending.generation,
                    }),
                ));
            }
        }

        // Commit succeeded: replace in-memory state, then schedule the
        // active-only native load (never during the transaction).
        let RestoreAssembly {
            group,
            summary,
            active_web,
        } = assembly;
        if let Some(group) = group {
            if let Some(slot) = inner
                .session
                .groups
                .iter_mut()
                .find(|slot| slot.id == ctx.group_id)
            {
                *slot = group;
            }
        }
        if let Some(active) = summary.active_tab_id.clone() {
            inner.session.touch_active(&ctx.group_id, Some(active));
        }
        inner.pending = None;
        inner.prompt_dismissed = false;
        inner.working_generation = working_generation;
        inner.session.bump();
        let load_ok = self.schedule_restored_load(
            inner,
            app,
            &ctx.group_id,
            active_web.as_deref(),
            summary.active_tab_id.as_deref(),
        );
        let window = ctx.window.clone();
        self.push_snapshot(inner, &window);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "restored": summary.added,
                "generation": pending.generation,
                "activeTabId": summary.active_tab_id,
                "ok": load_ok,
                "skipped": summary.skipped,
            }),
        ))
    }

    pub(crate) fn act_session_defer(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let Some(generation) = inner.pending.as_ref().map(|pending| pending.generation) else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "deferred": false }),
            ));
        };
        // Defer keeps the stored pending row. Verify the in-memory generation
        // still matches it so a stale click cannot dismiss a newer generation.
        let stored = match inner.history.as_ref() {
            Some(history) => history.pending_generation()?,
            None => None,
        };
        if stored != Some(generation) {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({
                    "deferred": false,
                    "stale": true,
                    "generation": generation,
                }),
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
        let Some(pending) = inner.pending.as_ref().cloned() else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "discarded": false }),
            ));
        };
        // Delete only the generation captured from memory, atomically.
        let outcome = {
            let Some(history) = inner.history.as_mut() else {
                return Err(BrowserError::storage("history-unavailable"));
            };
            history.delete_pending_generation(pending.generation)?
        };
        if outcome == PendingDeleteOutcome::Stale {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({
                    "discarded": false,
                    "stale": true,
                    "generation": pending.generation,
                }),
            ));
        }
        // Only after the delete committed do we update in-memory state.
        inner.pending = None;
        inner.prompt_dismissed = false;
        inner.session.bump();
        self.push_snapshots_for_leases(inner);
        let _ = ctx;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "discarded": true, "generation": pending.generation }),
        ))
    }

    /// Load at most the active restored web tab after the restore transaction
    /// committed, then sync visible views. Other restored pages stay deferred.
    fn schedule_restored_load(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        group_id: &str,
        active_web: Option<&str>,
        active_tab_id: Option<&str>,
    ) -> bool {
        let mut load_ok = true;
        if let Some(tab_id) = active_web {
            if let Some(tab) = inner.session.tab_mut(tab_id) {
                tab.nav_id = 1;
                tab.phase = TabPhase::Loading;
                tab.pending_url = tab.pending_url.clone();
            }
            #[cfg(test)]
            RESTORE_LOAD_ATTEMPTS.with(|count| count.set(count.get() + 1));
            load_ok = load_tab_view(inner, app, tab_id);
        }
        if let Some(active) = active_tab_id {
            super::session_tabs::sync_visible_tab(
                inner,
                &ctx_window(inner, group_id),
                group_id,
                Some(active),
            );
        }
        load_ok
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
                self.push_notice(
                    inner,
                    MAIN_WINDOW,
                    None,
                    "STORAGE_FAILED",
                    Some(&detail),
                    Some("retry"),
                    None,
                );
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
                let mut tab = TabState::placeholder();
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

/// Assemble the post-restore target group in independent temporary state
/// without touching native views, the live session or storage. Existing tabs
/// are kept; duplicate targets are skipped; only the globally last active page
/// is marked as the load target.
fn assemble_restored(
    session: &SessionState,
    group_id: &str,
    entries: &[RestoreEntry],
    last_active_id: Option<&str>,
    allow_scripts: bool,
) -> RestoreAssembly {
    let mut summary = RestoreSummary::default();
    let Some(mut group) = session.group(group_id).cloned() else {
        return RestoreAssembly {
            group: None,
            summary,
            active_web: None,
        };
    };
    // Existing canonical targets so restore never duplicates open pages.
    let mut existing_web: Vec<String> = Vec::new();
    let mut existing_local: Vec<String> = Vec::new();
    let mut existing_ids: Vec<String> = Vec::new();
    for group in &session.groups {
        for tab in &group.tabs {
            existing_ids.push(tab.id.clone());
            match tab.kind {
                TabKind::Web => {
                    if let Some(url) = tab.committed_url.as_deref().or(tab.pending_url.as_deref()) {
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
    let has_restorable = entries
        .iter()
        .any(|entry| entry.status == RestoreStatus::Restorable);
    if has_restorable {
        // Only Core's unused auto-placeholder is replaced by the restored
        // group; user-created blanks, pinned/edited blanks and any page the
        // user opened (or moved in) before restoring are kept.
        group
            .tabs
            .retain(|tab| !tab.is_unused_placeholder());
        if let Some(active) = group.active_tab_id.clone() {
            if !group.tabs.iter().any(|tab| tab.id == active) {
                group.active_tab_id = None;
            }
        }
    } else if group.tabs.is_empty() {
        // Ensure the target group always has a page if nothing is restored.
        let mut blank = TabState::placeholder();
        blank.id = new_id("tab");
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
                if existing_web.iter().any(|existing| *existing == url) {
                    // Find the existing tab to honour the global active page.
                    if is_active_entry {
                        if let Some(active_id) = group
                            .tabs
                            .iter()
                            .chain(
                                session
                                    .groups
                                    .iter()
                                    .filter(|other| other.id != group_id)
                                    .flat_map(|other| other.tabs.iter()),
                            )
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
                // Restored web entries are checkpointed GET targets only.
                tab.nav_method_known = true;
                tab.nav_committed = false;
                let tab_id = tab.id.clone();
                existing_web.push(url);
                existing_ids.push(tab_id.clone());
                group.tabs.push(tab);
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
                        if let Some(active_id) = group
                            .tabs
                            .iter()
                            .chain(
                                session
                                    .groups
                                    .iter()
                                    .filter(|other| other.id != group_id)
                                    .flat_map(|other| other.tabs.iter()),
                            )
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
                let mut tab = TabState::web(
                    None,
                    title,
                    TabPhase::Deferred,
                    entry.pinned,
                    clamp_zoom(entry.zoom),
                );
                tab.id = if entry.id.is_empty() || existing_ids.contains(&entry.id) {
                    new_id("tab")
                } else {
                    entry.id.clone()
                };
                tab.kind = TabKind::Local;
                let source = entry.source.clone().unwrap_or_else(|| "local".to_string());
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
                group.tabs.push(tab);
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
        group.active_tab_id = Some(active.clone());
        summary.active_tab_id = Some(active);
    }
    summary.added = created.len();
    if group.tabs.is_empty() {
        let mut blank = TabState::placeholder();
        blank.id = new_id("tab");
        group.active_tab_id = Some(blank.id.clone());
        group.tabs.push(blank);
    }
    // Only the active newly restored web page is loaded; all other restored
    // pages stay deferred.
    let active_web = summary.active_tab_id.clone().filter(|id| {
        created
            .iter()
            .any(|(tab_id, is_web)| tab_id == id && *is_web)
    });
    RestoreAssembly {
        group: Some(group),
        summary,
        active_web,
    }
}

#[derive(Debug, Default)]
struct RestoreAssembly {
    group: Option<GroupState>,
    summary: RestoreSummary,
    active_web: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct RestoreSummary {
    pub added: usize,
    pub skipped: usize,
    pub active_tab_id: Option<String>,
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
        .or_else(|| {
            existing
                .last_active_id
                .filter(|id| entries.iter().any(|entry| &entry.id == id))
        });
    PendingData::new(
        fresh.generation.max(existing.generation).saturating_add(1),
        entries,
        last_active_id,
    )
}
