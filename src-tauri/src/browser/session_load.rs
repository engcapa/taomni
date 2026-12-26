//! R06: Core-owned load scheduling for tabs created by `browser_request_open`.
//!
//! `request_open` records a load claim for the newly created Loading web tab in
//! the same state mutation that adds the tab. When the target window already
//! owns an active lease, the engine is attached and a route is admitted, the
//! claim is queued and executed right after the request mutation is released.
//! When the target is not mounted or not ready, the claim stays `Waiting` and
//! `start_pending_loads` promotes it on mount through the same dedupe key.
//!
//! Every execution re-validates the tab, owner group/window, lease/epoch, nav
//! generation, transfer lock, vault lock, route admission and request expiry
//! before touching the driver. Close, transfer, vault lock, proxy failure and
//! expiry therefore cancel a late load instead of reviving it. Failure marks
//! the tab Failed with its error and keeps `pendingUrl` as the retry target;
//! dispatch success from `request_open` is never reported as page success.

use super::model::*;
use super::service::{BrowserService, Inner};
use super::session_ops::{ensure_not_vault_locked, require_route};
use super::session_tab_support::{LoadTrace, load_tab_view_traced, sync_document_event_tab};
use super::store::now_ms;
use std::sync::Arc;
use tauri::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadClaimState {
    /// request_open added the tab before the target window was mounted/ready.
    Waiting,
    /// Target was mounted/ready; a ready job is queued for immediate execution.
    Scheduled,
    /// The claim is being executed under the state lock.
    Executing,
    /// The load was dispatched to the driver (or simulated ready in tests).
    Loaded,
    /// The load was cancelled or failed; the tab carries the error/retry target.
    Failed,
    /// Superseded/closed/transferred before execution; no error is recorded.
    Cancelled,
}

#[derive(Debug, Clone)]
pub(crate) struct LoadClaim {
    pub request_id: String,
    pub operation_id: String,
    pub tab_id: String,
    pub nav_id: u64,
    pub group_id: String,
    pub window: String,
    pub source_window: String,
    pub created_at: u64,
    pub expires_at: u64,
    pub state: LoadClaimState,
}

/// Dedupe key for one request_open load: request/operation plus the logical
/// tab and navigation generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadJob {
    pub request_id: String,
    pub operation_id: String,
    pub tab_id: String,
    pub nav_id: u64,
}

#[derive(Debug, Default)]
pub(crate) struct LoadScheduler {
    pub(crate) claims: Vec<LoadClaim>,
    pub(crate) queue: Vec<LoadJob>,
    #[cfg(test)]
    pub(crate) test_engine_ready: bool,
    #[cfg(test)]
    pub(crate) defer_execution: bool,
    #[cfg(test)]
    pub(crate) test_now_ms: Option<u64>,
    #[cfg(test)]
    pub(crate) test_loads: Vec<super::session_tab_support::TestLoadRecord>,
    #[cfg(test)]
    pub(crate) test_fail_next: Option<BrowserError>,
    #[cfg(test)]
    pub(crate) test_ensure_success: bool,
}

impl LoadScheduler {
    pub(crate) fn clear_pending(&mut self) {
        self.claims.clear();
        self.queue.clear();
    }
}

#[derive(Debug, Clone)]
struct TabLoadInfo {
    group_id: String,
    window: String,
    nav_id: u64,
    pending_url: Option<String>,
    kind: TabKind,
    phase: TabPhase,
    view_ready: bool,
}

fn scheduler_now(inner: &Inner) -> u64 {
    #[cfg(test)]
    if let Some(now) = inner.session.load_schedule.test_now_ms {
        return now;
    }
    #[cfg(not(test))]
    let _ = inner;
    now_ms()
}

/// Physical engine readiness for scheduling (without route admission so a
/// proxy failure is surfaced as a failed tab/error rather than silent waiting).
fn engine_ready(inner: &Inner, app: Option<&AppHandle>) -> bool {
    #[cfg(test)]
    if inner.session.load_schedule.test_engine_ready {
        return true;
    }
    inner.driver.is_some() && app.is_some() && !inner.down && !inner.exiting
}

fn lease_matches(inner: &Inner, window: &str, group_id: &str) -> bool {
    inner
        .session
        .active_lease_for(window)
        .is_some_and(|lease| lease.group_id == group_id && lease.epoch == inner.session.epoch)
}

fn tab_load_info(inner: &Inner, tab_id: &str) -> Option<TabLoadInfo> {
    let (group_index, tab_index) = inner.session.locate_tab(tab_id)?;
    let group = &inner.session.groups[group_index];
    let tab = &group.tabs[tab_index];
    Some(TabLoadInfo {
        group_id: group.id.clone(),
        window: group.window_label.clone(),
        nav_id: tab.nav_id,
        pending_url: tab.pending_url.clone(),
        kind: tab.kind,
        phase: tab.phase,
        view_ready: tab.view_ready,
    })
}

fn pending_web_info(info: &TabLoadInfo) -> bool {
    info.kind == TabKind::Web
        && info.pending_url.is_some()
        && info.phase == TabPhase::Loading
        && !info.view_ready
}

fn prune_claims(inner: &mut Inner) {
    let live: Vec<(String, u64)> = inner
        .session
        .groups
        .iter()
        .flat_map(|group| group.tabs.iter().map(|tab| (tab.id.clone(), tab.nav_id)))
        .collect();
    let sched = &mut inner.session.load_schedule;
    sched.claims.retain(|claim| {
        live.iter()
            .any(|(tab, nav)| *tab == claim.tab_id && *nav == claim.nav_id)
    });
    while sched.claims.len() > 256 {
        let Some(position) = sched.claims.iter().position(|claim| {
            matches!(
                claim.state,
                LoadClaimState::Loaded | LoadClaimState::Failed | LoadClaimState::Cancelled
            )
        }) else {
            break;
        };
        sched.claims.remove(position);
    }
}

fn find_claim_by_job(sched: &LoadScheduler, job: &LoadJob) -> Option<usize> {
    sched.claims.iter().position(|claim| {
        claim.request_id == job.request_id
            && claim.operation_id == job.operation_id
            && claim.tab_id == job.tab_id
            && claim.nav_id == job.nav_id
    })
}

fn find_claim_by_tab_nav(sched: &LoadScheduler, tab_id: &str, nav_id: u64) -> Option<usize> {
    sched
        .claims
        .iter()
        .rposition(|claim| claim.tab_id == tab_id && claim.nav_id == nav_id)
}

fn find_claim_by_key(sched: &LoadScheduler, claim: &LoadClaim) -> Option<usize> {
    sched.claims.iter().position(|candidate| {
        candidate.request_id == claim.request_id
            && candidate.operation_id == claim.operation_id
            && candidate.tab_id == claim.tab_id
            && candidate.nav_id == claim.nav_id
    })
}

fn expired_error() -> BrowserError {
    BrowserError::new(ErrorCode::Timeout, true).detail("open-request-expired")
}

#[allow(clippy::too_many_arguments)]
fn push_claim_for_tab(
    inner: &mut Inner,
    tab_id: &str,
    info: &TabLoadInfo,
    request_id: &str,
    operation_id: &str,
    source_window: &str,
    created_at: u64,
    expires_at: u64,
) -> usize {
    let claim = LoadClaim {
        request_id: request_id.to_string(),
        operation_id: operation_id.to_string(),
        tab_id: tab_id.to_string(),
        nav_id: info.nav_id,
        group_id: info.group_id.clone(),
        window: info.window.clone(),
        source_window: source_window.to_string(),
        created_at,
        expires_at,
        state: LoadClaimState::Waiting,
    };
    inner.session.load_schedule.claims.push(claim);
    inner.session.load_schedule.claims.len() - 1
}

fn spawn_open_load_timeout(service: &Arc<BrowserService>) {
    if service.app_handle().is_none() {
        return;
    }
    let weak = Arc::downgrade(service);
    let _ = std::thread::Builder::new()
        .name("browser-open-timeout".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(
                OPEN_REQUEST_TIMEOUT_MS + 40,
            ));
            if let Some(service) = weak.upgrade() {
                service.expire_open_loads_at(now_ms());
            }
        });
}

impl BrowserService {
    /// Phase 1 (inside `request_open`'s state mutation): record the claim and,
    /// when the target already owns a ready mount, enqueue the immediate job.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn schedule_open_load(
        self: &Arc<Self>,
        inner: &mut Inner,
        group_id: &str,
        window: &str,
        tab_id: &str,
        request_id: &str,
        operation_id: &str,
        source_window: &str,
    ) {
        prune_claims(inner);
        let Some(info) = tab_load_info(inner, tab_id) else {
            return;
        };
        if !pending_web_info(&info) || info.group_id != group_id || info.window != window {
            return;
        }
        if inner.session.load_schedule.claims.iter().any(|claim| {
            claim.request_id == request_id
                && claim.operation_id == operation_id
                && claim.tab_id == tab_id
                && claim.nav_id == info.nav_id
        }) {
            return;
        }
        let now = scheduler_now(inner);
        let expires_at = now.saturating_add(OPEN_REQUEST_TIMEOUT_MS);
        let index = push_claim_for_tab(
            inner,
            tab_id,
            &info,
            request_id,
            operation_id,
            source_window,
            now,
            expires_at,
        );
        if inner.vault_locked {
            // A link opened while the vault is locked fails closed immediately
            // (even before a window mounts); unlocking never auto-replays it.
            if let Err(error) = ensure_not_vault_locked(inner) {
                let claim = inner.session.load_schedule.claims[index].clone();
                self.fail_late_claim(inner, index, &claim, error, false);
            }
            return;
        }
        let physical_ready = lease_matches(inner, window, group_id)
            && !inner.down
            && !inner.exiting
            && inner.session.transfer_locking(tab_id).is_none()
            && engine_ready(inner, self.app_handle().as_ref());
        if physical_ready {
            inner.session.load_schedule.claims[index].state = LoadClaimState::Scheduled;
            let job = LoadJob {
                request_id: request_id.to_string(),
                operation_id: operation_id.to_string(),
                tab_id: tab_id.to_string(),
                nav_id: info.nav_id,
            };
            if !inner.session.load_schedule.queue.contains(&job) {
                inner.session.load_schedule.queue.push(job);
            }
        } else if self.app_handle().is_some() {
            spawn_open_load_timeout(self);
        }
    }

    /// Phase 2: execute jobs queued by ready `request_open` targets. Called
    /// under the state lock after the dispatch state mutation; re-validates
    /// every precondition before the driver boundary.
    pub(crate) fn drain_scheduled_loads(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
    ) {
        if inner.session.load_schedule.queue.is_empty() {
            return;
        }
        let jobs = std::mem::take(&mut inner.session.load_schedule.queue);
        for job in jobs {
            self.execute_scheduled_job(inner, app, &job);
        }
    }

    /// Test-only entry point to execute deferred queued loads after simulating
    /// close/transfer/lock/route/expiry between scheduling and execution.
    #[cfg(test)]
    pub(crate) fn run_scheduled_loads_for_test(self: &Arc<Self>, app: Option<&AppHandle>) {
        {
            let mut inner = self.lock();
            self.drain_scheduled_loads(&mut inner, app);
        }
        self.flush();
    }

    fn execute_scheduled_job(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        job: &LoadJob,
    ) {
        let Some(index) = find_claim_by_job(&inner.session.load_schedule, job) else {
            return;
        };
        if inner.session.load_schedule.claims[index].state != LoadClaimState::Scheduled {
            return;
        }
        let claim = inner.session.load_schedule.claims[index].clone();
        let Some(info) = tab_load_info(inner, &claim.tab_id) else {
            inner.session.load_schedule.claims.remove(index);
            return;
        };
        if info.group_id != claim.group_id
            || info.window != claim.window
            || info.nav_id != claim.nav_id
        {
            // Closed tab, changed owner or a newer navigation generation: the
            // old late load is cancelled (transfer/mount paths own the new one).
            inner.session.load_schedule.claims.remove(index);
            return;
        }
        if !pending_web_info(&info) {
            inner.session.load_schedule.claims[index].state = if info.view_ready {
                LoadClaimState::Loaded
            } else {
                LoadClaimState::Cancelled
            };
            return;
        }
        let now = scheduler_now(inner);
        if now >= claim.expires_at {
            self.fail_late_claim(inner, index, &claim, expired_error(), true);
            return;
        }
        if inner.down || inner.exiting {
            inner.session.load_schedule.claims[index].state = LoadClaimState::Cancelled;
            return;
        }
        if inner.session.transfer_locking(&claim.tab_id).is_some() {
            // Never load a transfer-locked tab; the final owner resumes the
            // pending load through `start_pending_loads` when it mounts/commits.
            inner.session.load_schedule.claims[index].state = LoadClaimState::Waiting;
            return;
        }
        if inner
            .session
            .transfers
            .iter()
            .any(|transfer| transfer.target_group_id == claim.group_id)
        {
            // A prepared transfer is about to own this group; do not race the
            // commit. The commit path resumes pending loads through the mount
            // fallback once ownership is committed.
            inner.session.load_schedule.claims[index].state = LoadClaimState::Waiting;
            return;
        }
        if let Err(error) = ensure_not_vault_locked(inner) {
            self.fail_late_claim(inner, index, &claim, error, false);
            return;
        }
        if !lease_matches(inner, &claim.window, &claim.group_id) {
            // Target unmounted before execution: keep the fallback pending.
            inner.session.load_schedule.claims[index].state = LoadClaimState::Waiting;
            return;
        }
        if !engine_ready(inner, app) {
            inner.session.load_schedule.claims[index].state = LoadClaimState::Waiting;
            return;
        }
        if let Err(error) = require_route(inner) {
            self.fail_late_claim(inner, index, &claim, error, false);
            return;
        }
        self.run_claimed_load(inner, app, index, &claim, "request-open");
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn run_claimed_load(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        index: usize,
        claim: &LoadClaim,
        origin: &'static str,
    ) {
        if let Some(current) = inner.session.load_schedule.claims.get_mut(index) {
            current.state = LoadClaimState::Executing;
        }
        let trace = LoadTrace {
            request_id: claim.request_id.clone(),
            operation_id: claim.operation_id.clone(),
            source_window: claim.source_window.clone(),
            origin,
        };
        let ok = load_tab_view_traced(inner, app, &claim.tab_id, trace);
        if ok {
            if let Some(current) = inner.session.load_schedule.claims.get_mut(index) {
                current.state = LoadClaimState::Loaded;
            }
            if tab_load_info(inner, &claim.tab_id).is_some_and(|info| {
                info.group_id == claim.group_id
                    && info.window == claim.window
                    && info.nav_id == claim.nav_id
            }) {
                sync_document_event_tab(self, inner, &claim.window, &claim.group_id, &claim.tab_id);
            }
        } else {
            if let Some(current) = inner.session.load_schedule.claims.get_mut(index) {
                current.state = LoadClaimState::Failed;
            }
            self.finish_failed_load(inner, claim);
        }
    }

    fn finish_failed_load(self: &Arc<Self>, inner: &mut Inner, claim: &LoadClaim) {
        let Some(info) = tab_load_info(inner, &claim.tab_id) else {
            return;
        };
        if info.group_id != claim.group_id || info.window != claim.window {
            return;
        }
        inner.session.bump();
        sync_document_event_tab(self, inner, &claim.window, &claim.group_id, &claim.tab_id);
        self.push_tab_event(inner, &claim.tab_id, &claim.window);
        self.push_snapshot(inner, &claim.window);
        self.persist_checkpoint(inner, &claim.window);
    }

    /// Cancel a pending load with an error, keeping `pendingUrl` as the retry
    /// target and never marking the page loaded.
    fn fail_late_claim(
        self: &Arc<Self>,
        inner: &mut Inner,
        index: usize,
        claim: &LoadClaim,
        error: BrowserError,
        notify_expiry: bool,
    ) {
        if let Some(current) = inner.session.load_schedule.claims.get_mut(index) {
            current.state = LoadClaimState::Failed;
        }
        let Some(info) = tab_load_info(inner, &claim.tab_id) else {
            return;
        };
        if info.group_id != claim.group_id
            || info.window != claim.window
            || info.nav_id != claim.nav_id
            || !pending_web_info(&info)
        {
            return;
        }
        if let Some(tab) = inner.session.tab_mut(&claim.tab_id) {
            tab.phase = TabPhase::Failed;
            tab.error = Some(error);
            tab.view_ready = false;
            // Keep pending_url as the retry target; never mark loaded.
        }
        inner.session.bump();
        sync_document_event_tab(self, inner, &claim.window, &claim.group_id, &claim.tab_id);
        self.push_tab_event(inner, &claim.tab_id, &claim.window);
        self.push_snapshot(inner, &claim.window);
        self.persist_checkpoint(inner, &claim.window);
        if notify_expiry {
            let source = if claim.source_window.is_empty() {
                claim.window.as_str()
            } else {
                claim.source_window.as_str()
            };
            self.push_notice(
                inner,
                source,
                Some(&claim.tab_id),
                "TIMEOUT",
                Some("open-request-expired"),
                Some("retry"),
                None,
            );
        }
    }

    /// Request timeout: cancel late loads whose open request expired before the
    /// target mounted or before the queued load executed.
    pub(crate) fn expire_open_loads_at(self: &Arc<Self>, now: u64) {
        let mut changed = false;
        {
            let mut inner = self.lock();
            let expired: Vec<LoadClaim> = inner
                .session
                .load_schedule
                .claims
                .iter()
                .filter(|claim| {
                    matches!(
                        claim.state,
                        LoadClaimState::Waiting | LoadClaimState::Scheduled
                    ) && now >= claim.expires_at
                })
                .cloned()
                .collect();
            if expired.is_empty() {
                return;
            }
            for claim in expired {
                inner.session.load_schedule.queue.retain(|job| {
                    !(job.request_id == claim.request_id
                        && job.operation_id == claim.operation_id
                        && job.tab_id == claim.tab_id
                        && job.nav_id == claim.nav_id)
                });
                let Some(index) = find_claim_by_key(&inner.session.load_schedule, &claim) else {
                    continue;
                };
                if !matches!(
                    inner.session.load_schedule.claims[index].state,
                    LoadClaimState::Waiting | LoadClaimState::Scheduled
                ) {
                    continue;
                }
                let still_pending = tab_load_info(&inner, &claim.tab_id).is_some_and(|info| {
                    info.group_id == claim.group_id
                        && info.window == claim.window
                        && info.nav_id == claim.nav_id
                        && pending_web_info(&info)
                });
                if still_pending {
                    self.fail_late_claim(&mut inner, index, &claim, expired_error(), true);
                    changed = true;
                } else {
                    // Tab already closed/moved/advanced: only the stale claim is dropped.
                    inner.session.load_schedule.claims.remove(index);
                }
            }
        }
        if changed {
            self.flush();
        }
    }
}

/// Fallback used by `browser_open`: promote `Waiting` claims (or synthesize a
/// claim for a pending Loading tab) through the same dedupe and admission path.
pub(crate) fn start_pending_loads_for_group(
    service: &Arc<BrowserService>,
    inner: &mut Inner,
    app: Option<&AppHandle>,
    group_id: &str,
) {
    let Some(group) = inner.session.group(group_id) else {
        return;
    };
    let window = group.window_label.clone();
    let pending: Vec<(String, u64)> = group
        .tabs
        .iter()
        .filter(|tab| {
            tab.kind == TabKind::Web
                && !tab.view_ready
                && tab.pending_url.is_some()
                && tab.phase == TabPhase::Loading
        })
        .map(|tab| (tab.id.clone(), tab.nav_id))
        .collect();
    if pending.is_empty() {
        return;
    }
    prune_claims(inner);
    for (tab_id, nav_id) in pending {
        let Some(info) = tab_load_info(inner, &tab_id) else {
            continue;
        };
        if info.group_id != group_id || info.window != window || info.nav_id != nav_id {
            continue;
        }
        if !pending_web_info(&info) {
            continue;
        }
        let now = scheduler_now(inner);
        let mut index = find_claim_by_tab_nav(&inner.session.load_schedule, &tab_id, nav_id);
        if let Some(existing) = index {
            let claim = inner.session.load_schedule.claims[existing].clone();
            let ownership_changed = claim.group_id != info.group_id || claim.window != info.window;
            if ownership_changed {
                // Transferred before execution: cancel the old owner's claim.
                // Never-loaded claims are re-homed to the new owner with the
                // same request/operation/tab/nav identity and original expiry;
                // an already loaded/failed claim means the moved tab was
                // already handled at the old owner.
                match claim.state {
                    LoadClaimState::Loaded | LoadClaimState::Failed => continue,
                    LoadClaimState::Waiting
                    | LoadClaimState::Scheduled
                    | LoadClaimState::Executing
                    | LoadClaimState::Cancelled => {
                        inner.session.load_schedule.claims.remove(existing);
                        index = Some(push_claim_for_tab(
                            inner,
                            &tab_id,
                            &info,
                            &claim.request_id,
                            &claim.operation_id,
                            &claim.source_window,
                            claim.created_at,
                            claim.expires_at,
                        ));
                    }
                }
            } else {
                match claim.state {
                    // The immediate request_open path owns Scheduled/Executing
                    // claims; skip so the later phase-2 execution loads once.
                    LoadClaimState::Scheduled | LoadClaimState::Executing => continue,
                    LoadClaimState::Loaded | LoadClaimState::Failed => continue,
                    LoadClaimState::Cancelled => {
                        inner.session.load_schedule.claims.remove(existing);
                        index = None;
                    }
                    LoadClaimState::Waiting => {}
                }
            }
        }
        let index = match index {
            Some(index) => index,
            None => push_claim_for_tab(
                inner,
                &tab_id,
                &info,
                "",
                "",
                &window,
                now,
                now.saturating_add(OPEN_REQUEST_TIMEOUT_MS),
            ),
        };
        let claim = inner.session.load_schedule.claims[index].clone();
        if claim.state != LoadClaimState::Waiting {
            continue;
        }
        if now >= claim.expires_at {
            service.fail_late_claim(inner, index, &claim, expired_error(), true);
            continue;
        }
        if inner.session.transfer_locking(&tab_id).is_some() {
            // Locked by a transfer; keep Waiting for the final owner/mount.
            continue;
        }
        if inner
            .session
            .transfers
            .iter()
            .any(|transfer| transfer.target_group_id == group_id)
        {
            continue;
        }
        if let Err(error) = ensure_not_vault_locked(inner) {
            service.fail_late_claim(inner, index, &claim, error, false);
            continue;
        }
        if inner.down || inner.exiting || !lease_matches(inner, &window, group_id) {
            continue;
        }
        if !engine_ready(inner, app) {
            continue;
        }
        if let Err(error) = require_route(inner) {
            service.fail_late_claim(inner, index, &claim, error, false);
            continue;
        }
        service.run_claimed_load(inner, app, index, &claim, "pending-mount");
    }
}
