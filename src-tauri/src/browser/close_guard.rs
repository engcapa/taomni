//! R02 close guard / coordinator and the shared frozen guard registry used by
//! R05 cross-window transfers.
//!
//! Close prep flushes nothing and destroys nothing: it freezes the exact ordered
//! target tabs, owner window, group revision, operation id, per-tab navigation
//! generation, local document state and platform leave protection. The shell
//! then resolves dirty local documents (save / discard / cancel) and calls
//! `close.commit`; commit revalidates the frozen state and applies the whole
//! batch in one critical section, or rejects with zero mutations. Legacy
//! `close*` actions stay available for direct callers/tests but are rejected
//! with `close-busy` while a guard is pending.
//!
//! Guards live in a side table keyed by the live service (`Weak` keeps the
//! allocation pinned so pointer reuse cannot leak guards across services); all
//! guard accesses happen while the service state lock is held, so frozen state
//! and session state are observed atomically.

use super::model::*;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::*;
use super::session_ops::{ensure_unlocked, locate_owned_tab};
use super::store::now_ms;
use super::view_transport::{LeaveItem, LeaveProbe, LeaveProbeState, ViewTransport};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, Weak};

pub(crate) use super::close_docs::{
    DecisionOutcome, validate_close_decisions, validate_close_docs, validate_exit_main_docs,
    validate_transfer_docs,
};
pub(crate) use super::close_exit_types::{
    ExitBatch, ExitRequestEvent, ExitStatusEvent, ExitWindow, ExitWindowStatus,
};

/// How long a prepared close may wait for the shell's save/discard decisions.
pub(crate) const CLOSE_GUARD_TTL_MS: u64 = 10 * 60 * 1000;
/// Fallback merge when a native close request reaches Core but the shell never
/// starts close preflight (old build / dead renderer) within this window.
pub(crate) const WINDOW_CLOSE_HOLD_MS: u64 = 1_500;
/// How long an app-exit batch may wait for all participating windows.
pub(crate) const EXIT_BATCH_TTL_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseKind {
    Tab,
    Others,
    Right,
    All,
    Window,
}

impl CloseKind {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw {
            "tab" => Some(Self::Tab),
            "others" => Some(Self::Others),
            "right" => Some(Self::Right),
            "all" => Some(Self::All),
            "window" => Some(Self::Window),
            _ => None,
        }
    }
}

/// Frozen local-tab projection, compared at commit to detect any state change.
#[derive(Debug, Clone)]
pub(crate) struct FrozenLocal {
    pub path: String,
    pub name: String,
    pub canonical_path: String,
    pub read_only: bool,
    pub read_only_reason: Option<String>,
    pub document_generation: u64,
    pub needs_open: bool,
    pub source: String,
    pub allow_network: bool,
    pub preview_present: bool,
}

/// Frozen per-tab invariants (ordered logical set member).
#[derive(Debug, Clone)]
pub(crate) struct FrozenTab {
    pub tab_id: String,
    pub kind: TabKind,
    pub nav_id: u64,
    pub phase: TabPhase,
    pub view_ready: bool,
    pub title: String,
    pub pinned: bool,
    pub local: Option<FrozenLocal>,
    /// Web tab that currently holds a loaded page (not blank/deferred/crashed).
    /// Only these pages can hold unsaved form input or a leave guard.
    pub loaded_web: bool,
    /// Sanitized `scheme://host[:port]` origin of the committed/pending page,
    /// used as a safe label when the platform cannot verify leave state.
    pub leave_source: String,
}

/// Frozen local-document snapshot validated against Core local-tab state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrozenDoc {
    pub tab_id: String,
    pub path: String,
    pub edit_version: u64,
    pub dirty: bool,
    pub read_only: bool,
    pub can_save: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct CloseGuard {
    pub operation_id: String,
    pub owner: String,
    pub kind: CloseKind,
    pub group_id: String,
    pub revision: u64,
    pub tab_ids: Vec<String>,
    pub anchor_tab_id: Option<String>,
    pub tabs: Vec<FrozenTab>,
    pub docs: Vec<FrozenDoc>,
    pub leave: Vec<LeaveItem>,
    pub platform_leave_supported: bool,
    pub created_at: u64,
    /// Part of an app-exit batch: commit confirms/approves instead of
    /// closing or merging tabs, and the window stays open until process exit.
    pub exit_batch: bool,
    /// App-exit batch operation id shared by every participating window.
    pub exit_batch_id: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct WindowCloseHold {
    pub window: String,
    pub created_at: u64,
    pub prepared: bool,
    pub guard_operation_id: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct TransferGuard {
    pub transfer_id: String,
    pub source_window: String,
    pub target_window: String,
    pub target_group_id: String,
    pub tab_ids: Vec<String>,
    pub frozen: Vec<FrozenTab>,
    pub docs: Vec<FrozenDoc>,
    pub requires_reload_confirm: bool,
    pub reload_tab_ids: Vec<String>,
    pub stay_tab_ids: Vec<String>,
    pub confirmed_reload: bool,
    pub leave: Vec<LeaveItem>,
    pub platform_leave_supported: bool,
    pub confirmed_leave: Vec<String>,
    pub merge_back: bool,
    /// True when this merge was started by the 1500 ms window-close fallback
    /// (proven lossless/empty window) rather than an explicit user commit.
    pub auto_timeout: bool,
    /// Native views already reparented by this commit; rollback relocates them.
    pub moved_view_ids: Vec<String>,
    pub created_at: u64,
}

/// Confirmation context Core freezes when a system close starts a merge-back.
#[derive(Debug, Clone, Default)]
pub(crate) struct MergeContext {
    pub frozen: Vec<FrozenTab>,
    pub docs: Vec<FrozenDoc>,
    pub confirmed_reload: bool,
    pub leave: Vec<LeaveItem>,
    pub platform_leave_supported: bool,
    pub confirmed_leave: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MergeStart {
    pub transfer_id: Option<String>,
    pub merged: bool,
    pub closing: bool,
    /// True when the window had no tabs/group and was immediately marked
    /// closing (legacy `start_merge_to_main_inner` return value).
    pub no_tabs: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct TransferTerminal {
    pub transfer_id: String,
    pub status: String,
    pub source_window: String,
    pub source_group_id: String,
    pub source_lease_id: String,
    pub source_epoch: u64,
    pub moved_tab_ids: Vec<String>,
    pub stay_tab_ids: Vec<String>,
}

#[derive(Default)]
pub(crate) struct GuardStore {
    pub close_guards: Vec<CloseGuard>,
    pub window_holds: Vec<WindowCloseHold>,
    pub transfer_guards: Vec<TransferGuard>,
    pub exit_batches: Vec<ExitBatch>,
    pub transfer_terminals: Vec<TransferTerminal>,
}

pub(crate) fn record_transfer_terminal(
    service: &Arc<BrowserService>,
    terminal: TransferTerminal,
) {
    with_guards(service, |store| {
        store
            .transfer_terminals
            .retain(|entry| entry.transfer_id != terminal.transfer_id);
        store.transfer_terminals.push(terminal);
        if store.transfer_terminals.len() > 128 {
            store.transfer_terminals.remove(0);
        }
    });
}

pub(crate) fn transfer_terminal(
    service: &Arc<BrowserService>,
    transfer_id: &str,
) -> Option<TransferTerminal> {
    with_guards(service, |store| {
        store
            .transfer_terminals
            .iter()
            .find(|entry| entry.transfer_id == transfer_id)
            .cloned()
    })
}

struct ServiceGuards {
    owner: Weak<BrowserService>,
    store: GuardStore,
}

static SERVICE_GUARDS: LazyLock<Mutex<Vec<ServiceGuards>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// Access the guard side table for one live service. Callers must hold the
/// service state lock (or be on the close-request timer path, which locks the
/// state first).
pub(crate) fn with_guards<R>(
    service: &Arc<BrowserService>,
    f: impl FnOnce(&mut GuardStore) -> R,
) -> R {
    let ptr = Arc::as_ptr(service) as usize;
    let mut list = SERVICE_GUARDS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    list.retain(|entry| entry.owner.upgrade().is_some());
    let index = match list
        .iter()
        .position(|entry| entry.owner.as_ptr() as usize == ptr)
    {
        Some(index) => index,
        None => {
            list.push(ServiceGuards {
                owner: Arc::downgrade(service),
                store: GuardStore::default(),
            });
            list.len() - 1
        }
    };
    f(&mut list[index].store)
}

pub(crate) fn prune_expired(store: &mut GuardStore, now: u64) {
    let removed_windows: Vec<String> = store
        .close_guards
        .iter()
        .filter(|guard| now.saturating_sub(guard.created_at) >= CLOSE_GUARD_TTL_MS)
        .map(|guard| guard.owner.clone())
        .collect();
    store
        .close_guards
        .retain(|guard| now.saturating_sub(guard.created_at) < CLOSE_GUARD_TTL_MS);
    for window in removed_windows {
        store.window_holds.retain(|hold| hold.window != window);
    }
    store
        .window_holds
        .retain(|hold| now.saturating_sub(hold.created_at) < CLOSE_GUARD_TTL_MS);
    let expired_batches: Vec<String> = store
        .exit_batches
        .iter()
        .filter(|batch| now.saturating_sub(batch.created_at) >= EXIT_BATCH_TTL_MS)
        .map(|batch| batch.operation_id.clone())
        .collect();
    for operation_id in expired_batches {
        if let Some(batch) = store
            .exit_batches
            .iter()
            .find(|batch| batch.operation_id == operation_id)
            .cloned()
        {
            store.close_guards.retain(|guard| !guard.exit_batch);
            for window in &batch.windows {
                store
                    .window_holds
                    .retain(|hold| hold.window != window.window);
            }
        }
        store
            .exit_batches
            .retain(|batch| batch.operation_id != operation_id);
    }
}

/// True while a close guard (or pending window-close hold) owns `window`.
pub(crate) fn close_busy(service: &Arc<BrowserService>, window: &str) -> bool {
    let now = now_ms();
    with_guards(service, |store| {
        prune_expired(store, now);
        store.close_guards.iter().any(|guard| guard.owner == window)
            || store.window_holds.iter().any(|hold| hold.window == window)
    })
}

/// True when the detached window already has a prepared close guard or a
/// pending close-request hold that has not been committed/cancelled.
pub(crate) fn window_close_pending(service: &Arc<BrowserService>, window: &str) -> bool {
    let now = now_ms();
    with_guards(service, |store| {
        prune_expired(store, now);
        store.close_guards.iter().any(|guard| guard.owner == window)
            || store.window_holds.iter().any(|hold| hold.window == window)
    })
}

pub(crate) fn ensure_window_close_hold(
    service: &Arc<BrowserService>,
    window: &str,
) -> (WindowCloseHold, bool) {
    let now = now_ms();
    with_guards(service, |store| {
        prune_expired(store, now);
        if let Some(existing) = store.window_holds.iter().find(|hold| hold.window == window) {
            return (existing.clone(), false);
        }
        let hold = WindowCloseHold {
            window: window.to_string(),
            created_at: now,
            prepared: false,
            guard_operation_id: None,
        };
        store.window_holds.push(hold.clone());
        (hold, true)
    })
}

pub(crate) fn clear_window_close_hold(service: &Arc<BrowserService>, window: &str) -> bool {
    with_guards(service, |store| {
        let before = store.window_holds.len();
        store.window_holds.retain(|hold| hold.window != window);
        store.window_holds.len() != before
    })
}

/// Called by the fallback timer: remove the hold if it is still the same
/// unprepared request. Returns true when the caller should run the fallback
/// merge for `window`.
pub(crate) fn take_expired_window_close_hold(
    service: &Arc<BrowserService>,
    window: &str,
    created_at: u64,
) -> bool {
    with_guards(service, |store| {
        let Some(index) = store
            .window_holds
            .iter()
            .position(|hold| hold.window == window && hold.created_at == created_at)
        else {
            return false;
        };
        if store.window_holds[index].prepared {
            return false;
        }
        store.window_holds.remove(index);
        true
    })
}

/// Spawn the bounded fallback merge if the shell does not begin close preflight
/// for a held native close request. `false` when the service handle is gone.
pub(crate) fn spawn_window_close_fallback(
    service: &Arc<BrowserService>,
    window: &str,
    created_at: u64,
) -> bool {
    let weak = Arc::downgrade(service);
    let window = window.to_string();
    std::thread::Builder::new()
        .name("browser-close-request".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(WINDOW_CLOSE_HOLD_MS));
            if let Some(service) = weak.upgrade() {
                service.expire_window_close_hold_at(&window, created_at);
            }
        })
        .is_ok()
}

pub(crate) fn drop_guard(
    service: &Arc<BrowserService>,
    operation_id: &str,
    owner: &str,
    clear_hold: bool,
) {
    with_guards(service, |store| {
        store
            .close_guards
            .retain(|guard| guard.operation_id != operation_id);
        if clear_hold {
            store.window_holds.retain(|hold| hold.window != owner);
        }
    });
}

fn freeze_local(tab: &TabState) -> Option<FrozenLocal> {
    let local = tab.local.as_ref()?;
    Some(FrozenLocal {
        path: local.path.clone(),
        name: local.name.clone(),
        canonical_path: local.canonical_path.clone(),
        read_only: local.read_only_reason.is_some(),
        read_only_reason: local.read_only_reason.clone(),
        document_generation: local.document_generation,
        needs_open: local.needs_open,
        source: local.source.clone(),
        allow_network: local.allow_network,
        preview_present: local.preview.is_some(),
    })
}

/// Freeze one live tab into the guard representation.
/// True when a web tab holds a live page that could carry unsaved form input.
/// Blank, deferred and crashed tabs have no page state to lose.
pub(crate) fn is_loaded_web(tab: &TabState) -> bool {
    tab.kind == TabKind::Web
        && !matches!(
            tab.phase,
            TabPhase::Blank | TabPhase::Deferred | TabPhase::Crashed
        )
        && (tab.committed_url.is_some()
            || matches!(
                tab.phase,
                TabPhase::Loading | TabPhase::Ready | TabPhase::Stopped
            ))
}

/// Sanitized `scheme://host[:port]` origin only; never path, query, userinfo
/// or credentials.
pub(crate) fn sanitize_leave_source(uri: &str) -> String {
    let Ok(parsed) = url::Url::parse(uri) else {
        return "page".to_string();
    };
    let Some(host) = parsed.host_str() else {
        return "page".to_string();
    };
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    match parsed.port() {
        Some(port) => format!("{}://{}:{}", parsed.scheme(), host, port),
        None => format!("{}://{}", parsed.scheme(), host),
    }
}

pub(crate) fn freeze_tab(tab: &TabState) -> FrozenTab {
    let loaded_web = is_loaded_web(tab);
    let source_url = tab
        .committed_url
        .as_deref()
        .or(tab.pending_url.as_deref())
        .unwrap_or_default();
    FrozenTab {
        tab_id: tab.id.clone(),
        kind: tab.kind,
        nav_id: tab.nav_id,
        phase: tab.phase,
        view_ready: tab.view_ready,
        title: tab.title.clone(),
        pinned: tab.pinned,
        local: freeze_local(tab),
        loaded_web,
        leave_source: sanitize_leave_source(source_url),
    }
}

/// Freeze an ordered owned target set, verifying ownership and transfer locks.
pub(crate) fn freeze_tabs(
    inner: &Inner,
    group_id: &str,
    tab_ids: &[String],
) -> Result<Vec<FrozenTab>, BrowserError> {
    let mut frozen = Vec::with_capacity(tab_ids.len());
    for tab_id in tab_ids {
        let (group_index, tab_index) = locate_owned_tab(inner, group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        frozen.push(freeze_tab(
            &inner.session.groups[group_index].tabs[tab_index],
        ));
    }
    Ok(frozen)
}

fn local_matches(frozen: &FrozenLocal, tab: &TabState) -> bool {
    let Some(local) = tab.local.as_ref() else {
        return false;
    };
    local.path == frozen.path
        && local.name == frozen.name
        && local.canonical_path == frozen.canonical_path
        && local.read_only_reason.is_some() == frozen.read_only
        && local.document_generation == frozen.document_generation
        && local.needs_open == frozen.needs_open
        && local.source == frozen.source
        && local.allow_network == frozen.allow_network
        && local.preview.is_some() == frozen.preview_present
}

/// Revalidate a frozen close target set against current session state.
pub(crate) fn revalidate_close_tabs(inner: &Inner, guard: &CloseGuard) -> Result<(), BrowserError> {
    let stale_error = || BrowserError::stale_owner("close-stale");
    let Some(group) = inner.session.group(&guard.group_id) else {
        return Err(stale_error());
    };
    if group.window_label != guard.owner {
        return Err(stale_error());
    }
    let mut positions = Vec::with_capacity(guard.tabs.len());
    for (frozen, id) in guard.tabs.iter().zip(guard.tab_ids.iter()) {
        if frozen.tab_id != *id {
            return Err(stale_error());
        }
        let (group_index, tab_index) =
            locate_owned_tab(inner, &guard.group_id, id).map_err(|_| stale_error())?;
        if inner.session.transfer_locking(id).is_some() {
            return Err(stale_error());
        }
        let live = &inner.session.groups[group_index].tabs[tab_index];
        if live.id != frozen.tab_id || live.kind != frozen.kind || live.nav_id != frozen.nav_id {
            return Err(stale_error());
        }
        match (&frozen.local, live.local.as_ref()) {
            (Some(local), Some(_)) => {
                if !local_matches(local, live) {
                    return Err(stale_error());
                }
            }
            (None, None) => {}
            _ => return Err(stale_error()),
        }
        positions.push(tab_index);
    }
    if !positions.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(stale_error());
    }
    match guard.kind {
        CloseKind::All | CloseKind::Window => {
            if group.tabs.len() != guard.tab_ids.len() {
                return Err(stale_error());
            }
        }
        CloseKind::Others => {
            let anchor = guard.anchor_tab_id.as_deref().ok_or_else(stale_error)?;
            if group.tabs.len() != guard.tab_ids.len() + 1
                || !group.tabs.iter().any(|tab| tab.id == anchor)
            {
                return Err(stale_error());
            }
        }
        CloseKind::Right => {
            let anchor = guard.anchor_tab_id.as_deref().ok_or_else(stale_error)?;
            let anchor_pos = group
                .tabs
                .iter()
                .position(|tab| tab.id == anchor)
                .ok_or_else(stale_error)?;
            let after: Vec<&str> = group.tabs[anchor_pos + 1..]
                .iter()
                .map(|tab| tab.id.as_str())
                .collect();
            if after.len() != guard.tab_ids.len()
                || after
                    .iter()
                    .zip(guard.tab_ids.iter())
                    .any(|(live, frozen)| live != &frozen.as_str())
            {
                return Err(stale_error());
            }
        }
        CloseKind::Tab => {
            if guard.tab_ids.len() != 1 || guard.tabs.len() != 1 {
                return Err(stale_error());
            }
        }
    }
    Ok(())
}

pub(crate) fn leave_json(items: &[LeaveItem]) -> Vec<serde_json::Value> {
    items
        .iter()
        .map(|item| serde_json::json!({ "tabId": item.tab_id, "source": item.source }))
        .collect()
}

/// Non-destructive leave probe for the loaded web pages among `tabs`.
///
/// Blank/deferred/crashed pages and lossless moves produce an empty `Allowed`
/// probe and no prompt. When the transport cannot verify a loaded page, Core
/// keeps it as an explicit confirmation item and marks the probe `Unknown`.
pub(crate) fn probe_leave_for(transport: &dyn ViewTransport, tabs: &[FrozenTab]) -> LeaveProbe {
    if !transport.engine_present() {
        return LeaveProbe::allowed(true);
    }
    let loaded: Vec<&FrozenTab> = tabs
        .iter()
        .filter(|tab| tab.kind == TabKind::Web && tab.loaded_web)
        .collect();
    if loaded.is_empty() {
        return LeaveProbe::allowed(true);
    }
    let by_id: HashMap<&str, &FrozenTab> = loaded
        .iter()
        .map(|tab| (tab.tab_id.as_str(), *tab))
        .collect();
    let ids: Vec<String> = loaded.iter().map(|tab| tab.tab_id.clone()).collect();
    let mut raw = transport.probe_leave(&ids);
    raw.items
        .retain(|item| by_id.contains_key(item.tab_id.as_str()));
    let mut unknown: Vec<String> = raw
        .unknown_ids
        .into_iter()
        .filter(|id| by_id.contains_key(id.as_str()))
        .collect();
    if raw.state == LeaveProbeState::NeedsConfirm && raw.items.is_empty() {
        unknown = ids.clone();
    }
    if raw.state == LeaveProbeState::Unknown && unknown.is_empty() && raw.items.is_empty() {
        unknown = ids.clone();
    }
    if raw.state == LeaveProbeState::Allowed && !raw.items.is_empty() {
        raw.state = LeaveProbeState::NeedsConfirm;
    }
    let mut confirm_items = raw.items.clone();
    let mut seen: HashSet<String> = confirm_items
        .iter()
        .map(|item| item.tab_id.clone())
        .collect();
    for id in &unknown {
        if seen.insert(id.clone()) {
            if let Some(tab) = by_id.get(id.as_str()) {
                confirm_items.push(LeaveItem {
                    tab_id: id.clone(),
                    source: tab.leave_source.clone(),
                });
            }
        }
    }
    let state = if confirm_items.is_empty() {
        LeaveProbeState::Allowed
    } else if unknown.is_empty() {
        LeaveProbeState::NeedsConfirm
    } else {
        LeaveProbeState::Unknown
    };
    LeaveProbe {
        state,
        items: confirm_items,
        unknown_ids: Vec::new(),
        supported: raw.supported,
    }
}

/// True when every page requiring confirmation was confirmed by the shell.
pub(crate) fn leave_covered(probe: &LeaveProbe, confirmed: &[String]) -> bool {
    probe
        .items
        .iter()
        .all(|item| confirmed.iter().any(|id| id == &item.tab_id))
}

pub(crate) fn leave_state_str(state: LeaveProbeState) -> &'static str {
    state.as_str()
}

pub(crate) fn item_json(tab: &FrozenTab, order: usize, docs: &[FrozenDoc]) -> serde_json::Value {
    let mut value = serde_json::json!({
        "tabId": tab.tab_id,
        "kind": tab.kind,
        "title": tab.title,
        "pinned": tab.pinned,
        "order": order,
        "navId": tab.nav_id,
        "phase": tab.phase,
        "loaded": tab.loaded_web,
    });
    if let Some(local) = tab.local.as_ref() {
        value["local"] = serde_json::json!({
            "path": local.path,
            "name": local.name,
            "readOnlyReason": local.read_only_reason,
            "documentGeneration": local.document_generation,
            "needsOpen": local.needs_open,
            "source": local.source,
            "allowNetwork": local.allow_network,
            "hasPreview": local.preview_present,
        });
    }
    if let Some(doc) = docs.iter().find(|doc| doc.tab_id == tab.tab_id) {
        value["doc"] = serde_json::json!({
            "path": doc.path,
            "editVersion": doc.edit_version,
            "dirty": doc.dirty,
            "readOnly": doc.read_only,
            "canSave": doc.can_save,
        });
    }
    value
}

pub(crate) fn dirty_json(docs: &[FrozenDoc]) -> Vec<serde_json::Value> {
    docs.iter()
        .filter(|doc| doc.dirty)
        .map(|doc| {
            serde_json::json!({
                "tabId": doc.tab_id,
                "path": doc.path,
                "editVersion": doc.edit_version,
                "readOnly": doc.read_only,
                "canSave": doc.can_save,
            })
        })
        .collect()
}

/// Push a pending window close request and spawn its fallback timer.
pub(crate) fn hold_window_close(
    service: &Arc<BrowserService>,
    window: &str,
) -> (WindowCloseHold, bool) {
    let (hold, created) = ensure_window_close_hold(service, window);
    if created {
        let _ = spawn_window_close_fallback(service, window, hold.created_at);
    }
    (hold, created)
}

/// Emit the directed window close job (used when a held/empty detached window
/// is ready to close).
pub(crate) fn close_detached_window_now(inner: &mut Inner, window: &str) {
    inner.closing_windows.insert(window.to_string());
    inner.outbox.push(EmitJob::CloseWindow {
        window: window.to_string(),
    });
}
