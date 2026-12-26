//! R05 transfer planning and frozen-state validation (see `transfer_merge.rs`
//! for commit/rollback/merge-to-main).

use super::close_guard::{FrozenDoc, FrozenTab, TransferGuard, freeze_tab};
use super::model::*;
use super::service::Inner;
use super::session::*;
use super::store::now_ms;
use super::view_transport::ViewTransport;
use std::collections::HashSet;

/// Frozen ordered logical set plus the native-view/configuration plan computed
/// from the currently live tabs and the active transport.
#[derive(Debug, Clone, Default)]
pub(crate) struct TransferPlan {
    /// Native views a live move must reparent (actual held views).
    pub move_view_ids: Vec<String>,
    /// Safe GET pages rebuilt on the target on a non-live platform.
    pub reload_ids: Vec<String>,
    /// Web pages (POST/unknown method or non-replayable) kept in the source.
    pub stay_ids: Vec<String>,
    /// Expected native views that are missing (live-move failure).
    pub missing_view_ids: Vec<String>,
    /// Logical tabs that change owner (all frozen tabs minus `stay_ids`).
    pub moved_ids: Vec<String>,
    pub requires_reload_confirm: bool,
}

pub(crate) fn is_safe_get(tab: &TabState) -> bool {
    tab.kind == TabKind::Web
        && if tab.committed_url.is_some() {
            tab.committed_method_known
                && is_get_method(tab.committed_method.as_deref())
                && tab.is_navigation_get()
        } else {
            tab.pending_url.is_some() && tab.is_navigation_get()
        }
}

fn has_live_page(tab: &TabState) -> bool {
    tab.kind == TabKind::Web
        && (tab.view_ready
            || matches!(
                tab.phase,
                TabPhase::Ready | TabPhase::Loading | TabPhase::Stopped
            ))
}

/// Build the transfer plan for the frozen tabs (in frozen order).
pub(crate) fn plan_transfer(
    transport: &dyn ViewTransport,
    tabs: &[TabState],
    held: Option<&HashSet<String>>,
) -> TransferPlan {
    let mut plan = TransferPlan::default();
    if !transport.engine_present() {
        plan.moved_ids = tabs.iter().map(|tab| tab.id.clone()).collect();
        return plan;
    }
    if transport.live_move() {
        for tab in tabs {
            let id = tab.id.clone();
            plan.moved_ids.push(id.clone());
            if tab.kind != TabKind::Web {
                continue;
            }
            let expected =
                tab.view_ready && !matches!(tab.phase, TabPhase::Blank | TabPhase::Deferred);
            let live_page = matches!(
                tab.phase,
                TabPhase::Ready | TabPhase::Loading | TabPhase::Stopped
            );
            match held {
                Some(held) => {
                    if held.contains(&id) {
                        plan.move_view_ids.push(id);
                    } else if expected || live_page {
                        plan.missing_view_ids.push(id);
                    }
                }
                None => {
                    if expected {
                        plan.move_view_ids.push(id);
                    } else if live_page {
                        plan.missing_view_ids.push(id);
                    }
                }
            }
        }
        return plan;
    }
    // Non-live platform: rebuild only confirmed safe GET pages; keep POST and
    // unknown-method pages in the source window; move logical-only tabs.
    for tab in tabs {
        let id = tab.id.clone();
        if tab.kind == TabKind::Local || matches!(tab.phase, TabPhase::Blank | TabPhase::Deferred) {
            plan.moved_ids.push(id);
            continue;
        }
        if has_live_page(tab) {
            if is_safe_get(tab) {
                plan.reload_ids.push(id.clone());
                plan.moved_ids.push(id);
            } else {
                plan.stay_ids.push(id);
            }
        } else {
            // Failed/crashed web tabs without a native view move logically and
            // keep their retry state; nothing is loaded early.
            plan.moved_ids.push(id);
        }
    }
    plan.requires_reload_confirm = !plan.reload_ids.is_empty();
    plan
}

fn held_ids(transport: &dyn ViewTransport, ids: &[String]) -> Option<HashSet<String>> {
    transport
        .held_views(ids)
        .map(|views| views.into_iter().collect())
}

/// Query driver-held views and compute the current plan for a frozen tab set.
pub(crate) fn current_plan(
    transport: &dyn ViewTransport,
    frozen: &[FrozenTab],
    tabs: &[TabState],
) -> TransferPlan {
    let ids: Vec<String> = frozen.iter().map(|tab| tab.tab_id.clone()).collect();
    let held = held_ids(transport, &ids);
    plan_transfer(transport, tabs, held.as_ref())
}

fn stale_transfer() -> BrowserError {
    BrowserError::new(ErrorCode::StaleOwner, true).detail("transfer-stale")
}

/// Validate frozen transfer tabs against current session state (ownership,
/// transfer lock, navigation generation and local document identity).
pub(crate) fn validate_transfer_frozen(
    inner: &Inner,
    transfer: &TransferState,
    guard: &TransferGuard,
) -> Result<Vec<TabState>, BrowserError> {
    let Some(group) = inner.session.group(&transfer.source_group_id) else {
        return Err(stale_transfer());
    };
    if group.window_label != transfer.source_window {
        return Err(stale_transfer());
    }
    if guard.frozen.len() != transfer.tab_ids.len() {
        return Err(stale_transfer());
    }
    let mut current = Vec::with_capacity(guard.frozen.len());
    for (frozen, tab_id) in guard.frozen.iter().zip(transfer.tab_ids.iter()) {
        if &frozen.tab_id != tab_id {
            return Err(stale_transfer());
        }
        let Some((group_index, tab_index)) = inner.session.locate_tab(tab_id) else {
            return Err(stale_transfer());
        };
        if inner.session.groups[group_index].id != transfer.source_group_id {
            return Err(stale_transfer());
        }
        if inner
            .session
            .transfer_locking(tab_id)
            .map(|locking| locking.id.as_str())
            != Some(transfer.id.as_str())
        {
            return Err(stale_transfer());
        }
        let live = &inner.session.groups[group_index].tabs[tab_index];
        if live.id != frozen.tab_id || live.kind != frozen.kind || live.nav_id != frozen.nav_id {
            return Err(stale_transfer());
        }
        match (&frozen.local, live.local.as_ref()) {
            (Some(frozen_local), Some(local)) => {
                if local.path != frozen_local.path
                    || local.name != frozen_local.name
                    || local.canonical_path != frozen_local.canonical_path
                    || local.read_only_reason.is_some() != frozen_local.read_only
                    || local.source != frozen_local.source
                {
                    return Err(stale_transfer());
                }
            }
            (None, None) => {}
            _ => return Err(stale_transfer()),
        }
        current.push(live.clone());
    }
    Ok(current)
}

/// Build a synthetic guard for transfers created outside `transfer.prepare`
/// (system-close merge-back fallback and legacy direct tests).
pub(crate) fn synthetic_transfer_guard(
    inner: &Inner,
    transfer: &TransferState,
) -> Option<TransferGuard> {
    let group = inner.session.group(&transfer.source_group_id)?;
    let mut frozen = Vec::new();
    for id in &transfer.tab_ids {
        let (group_index, tab_index) = inner.session.locate_tab(id)?;
        if inner.session.groups[group_index].id != group.id {
            return None;
        }
        frozen.push(freeze_tab(
            &inner.session.groups[group_index].tabs[tab_index],
        ));
    }
    let created_at = now_ms();
    Some(TransferGuard {
        transfer_id: transfer.id.clone(),
        source_window: transfer.source_window.clone(),
        target_window: transfer.target_window.clone(),
        target_group_id: transfer.target_group_id.clone(),
        tab_ids: transfer.tab_ids.clone(),
        frozen,
        docs: Vec::<FrozenDoc>::new(),
        requires_reload_confirm: false,
        reload_tab_ids: Vec::new(),
        stay_tab_ids: Vec::new(),
        confirmed_reload: true,
        leave: Vec::new(),
        platform_leave_supported: true,
        confirmed_leave: Vec::new(),
        merge_back: transfer.close_source_on_commit,
        auto_timeout: false,
        moved_view_ids: Vec::new(),
        created_at,
    })
}
