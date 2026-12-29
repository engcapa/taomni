//! `browser_open` / `browser_snapshot` / `browser_release` /
//! `browser_request_open` / `browser_local_grant` and the `browser_apply`
//! dispatcher.
//!
//! Handlers run under the service state lock. Native driver, local preview and
//! download calls are safe under the lock because their callbacks only enqueue
//! onto the browser event worker channel; nothing in those subsystems calls
//! back into the service synchronously.

use super::identity::{BrowserBinding, BrowserContext, BrowserContextKind};
use super::local::{LocalGrantSummary, LocalService};
use super::model::*;
use super::network::{EgressMode, resolve_egress};
use super::policy::validate_web_url;
use super::preferences;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::*;
use super::session_tabs::sync_visible_tab;
use rusqlite::Connection;
use std::sync::Arc;
use tauri::AppHandle;

pub(crate) struct ActionCtx {
    pub window: String,
    pub group_id: String,
    pub lease_id: String,
    pub epoch: u64,
}

pub(crate) enum Entered {
    Proceed(ActionCtx),
    Done(BrowserApplyResult),
}

pub(crate) fn not_found(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail(detail)
}

pub(crate) fn stale(detail: &str) -> BrowserError {
    BrowserError::stale_owner(detail)
}

pub(crate) fn policy(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
}

pub(crate) fn invalid(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::InvalidUrl, false).detail(detail)
}

/// Validate a lease against the current epoch and calling window.
pub(crate) fn validate_lease(
    session: &SessionState,
    caller: &str,
    lease_id: &str,
    epoch: u64,
) -> Result<LeaseState, BrowserError> {
    let Some(lease) = session.lease(lease_id) else {
        return Err(stale("lease"));
    };
    if lease.window_label != caller {
        return Err(stale("window"));
    }
    if lease.epoch != epoch || lease.epoch != session.epoch {
        return Err(stale("epoch"));
    }
    Ok(lease.clone())
}

/// Check a lease, dedupe repeated request IDs and enforce `baseRevision` in the
/// same critical section as the mutation.
pub(crate) fn enter_action(
    inner: &mut Inner,
    caller: &str,
    lease_id: &str,
    epoch: u64,
    request_id: &str,
    base_revision: u64,
    check_revision: bool,
) -> Result<Entered, BrowserError> {
    let lease = validate_lease(&inner.session, caller, lease_id, epoch)?;
    if !request_id.is_empty() {
        if let Some(cached) = inner
            .applied_requests
            .iter()
            .find(|(window, id, _)| window == caller && id == request_id)
            .map(|(_, _, result)| result.clone())
        {
            return Ok(Entered::Done(cached));
        }
    }
    if check_revision && base_revision != inner.session.revision {
        return Ok(Entered::Done(BrowserApplyResult::conflict(
            inner.session.revision,
        )));
    }
    Ok(Entered::Proceed(ActionCtx {
        window: lease.window_label.clone(),
        group_id: lease.group_id.clone(),
        lease_id: lease.lease_id.clone(),
        epoch: lease.epoch,
    }))
}

/// Locate a tab and verify it belongs to the caller's group.
pub(crate) fn locate_owned_tab(
    inner: &Inner,
    group_id: &str,
    tab_id: &str,
) -> Result<(usize, usize), BrowserError> {
    match inner.session.locate_tab(tab_id) {
        Some((group_index, tab_index)) => {
            if inner.session.groups[group_index].id != group_id {
                return Err(stale("owner"));
            }
            Ok((group_index, tab_index))
        }
        None => Err(not_found("tab")),
    }
}

/// Reject mutations on tabs locked by an in-flight window transfer.
pub(crate) fn ensure_unlocked(inner: &Inner, tab_id: &str) -> Result<(), BrowserError> {
    if inner.session.transfer_locking(tab_id).is_some() {
        return Err(stale("transfer-locked"));
    }
    Ok(())
}

pub(crate) fn ensure_not_vault_locked(inner: &Inner) -> Result<(), BrowserError> {
    if inner.vault_locked {
        return Err(BrowserError::new(ErrorCode::PolicyDenied, true).detail("vault-locked"));
    }
    Ok(())
}

/// Resolve the local-HTML egress route from preferences. Fails closed with
/// `PROXY_FAILED` (never a direct fallback).
pub(crate) fn resolve_local_route(
    prefs: &BrowserPreferences,
    db: &Connection,
    vault: &crate::vault::Vault,
) -> Result<super::network::ResolvedEgress, BrowserError> {
    let mode = EgressMode::parse(&prefs.local_html.network.mode)?;
    resolve_egress(
        mode,
        &prefs.local_html.network.custom,
        &crate::proxy::default_app_proxy_path(),
        Some(db),
        Some(vault),
    )
}

/// Route guard used by navigation-like actions and scheduled/pending loads:
/// delegates to the authoritative fail-closed network admission (vault lock,
/// route gate version, pending/failed/unresolved routes).
pub(crate) fn require_route(inner: &Inner) -> Result<super::network::ResolvedEgress, BrowserError> {
    inner.admit_network()
}

fn target_lease_or_create(
    inner: &mut Inner,
    caller: &str,
    mount_id: &str,
    group_id_clean: Option<&str>,
    transfer_id_clean: Option<&str>,
) -> Result<(LeaseState, bool), BrowserError> {
    let is_main = caller == MAIN_WINDOW;
    let existing_index = if is_main {
        inner
            .session
            .groups
            .iter()
            .position(|group| group.kind == GroupKind::Main)
    } else {
        inner
            .session
            .groups
            .iter()
            .position(|group| group.window_label == caller)
    };
    let group_index = match existing_index {
        Some(index) => index,
        None => {
            if let Some(tid) = transfer_id_clean {
                if !inner
                    .session
                    .transfer(tid)
                    .is_some_and(|transfer| transfer.target_window == caller)
                {
                    return Err(stale("transfer"));
                }
            }
            let id = match group_id_clean {
                Some(id) if valid_group_id(id) => id.to_string(),
                _ => new_id("grp"),
            };
            let seq = inner.session.next_seq();
            inner.session.groups.push(GroupState {
                id,
                window_label: caller.to_string(),
                kind: if is_main {
                    GroupKind::Main
                } else {
                    GroupKind::Detached
                },
                active_tab_id: None,
                tabs: Vec::new(),
                created_seq: seq,
                layout: None,
            });
            inner.session.groups.len() - 1
        }
    };
    if let Some(tid) = transfer_id_clean {
        let Some(transfer) = inner.session.transfer(tid) else {
            return Err(stale("transfer"));
        };
        if transfer.target_window != caller {
            return Err(stale("transfer"));
        }
    }
    let target_group_id = inner.session.groups[group_index].id.clone();
    if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
        eprintln!(
            "[browser-debug] lease caller={caller} existing={existing_index:?} group={target_group_id} label={}",
            inner.session.groups[group_index].window_label
        );
    }
    if let Some(provided) = group_id_clean {
        if provided != target_group_id {
            return Err(stale("group"));
        }
    }
    let mut pending_target = false;
    let transfer_targeting_window = inner
        .session
        .transfers
        .iter()
        .any(|transfer| transfer.target_window == caller);
    for transfer in &mut inner.session.transfers {
        if transfer.target_window == caller && transfer.target_group_id == target_group_id {
            transfer.target_mounted = true;
            pending_target = true;
        }
    }
    // Empty groups get a New-tab placeholder, except mount targets of a pending
    // transfer: the transfer will populate the group, and creating a placeholder
    // here would leave an extra blank tab once the tabs arrive.
    if !pending_target
        && !transfer_targeting_window
        && inner.session.groups[group_index].tabs.is_empty()
    {
        let mut tab = TabState::placeholder();
        tab.id = new_id("tab");
        if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
            eprintln!(
                "[browser-debug] placeholder reason=mount caller={caller} group={target_group_id} tab={}",
                tab.id
            );
        }
        let group = &mut inner.session.groups[group_index];
        group.active_tab_id = Some(tab.id.clone());
        group.tabs.push(tab);
        let (gid, tid) = (group.id.clone(), group.active_tab_id.clone());
        inner.session.touch_active(&gid, tid);
    }
    let existing = inner
        .session
        .leases
        .iter()
        .find(|lease| {
            lease.window_label == caller
                && lease.mount_id == mount_id
                && lease.group_id == target_group_id
        })
        .cloned();
    let lease = match existing {
        Some(lease) => lease,
        None => {
            inner
                .session
                .leases
                .retain(|lease| lease.window_label != caller);
            let seq = inner.session.next_seq();
            let lease = LeaseState {
                lease_id: new_id("lease"),
                epoch: inner.session.epoch,
                group_id: target_group_id.clone(),
                window_label: caller.to_string(),
                mount_id: mount_id.to_string(),
                created_seq: seq,
            };
            inner.session.leases.push(lease.clone());
            // Force a fresh measurement before a pending transfer may commit.
            if let Some(group) = inner.session.group_mut(&target_group_id) {
                group.layout = None;
            }
            lease
        }
    };
    Ok((lease, pending_target))
}

impl BrowserService {
    pub(crate) fn browser_open(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        mount_id: &str,
        group_id: Option<&str>,
        transfer_id: Option<&str>,
        protocol: Option<u32>,
    ) -> Result<BrowserMount, BrowserError> {
        if self.paths.remote_browser() != (caller == super::service::REMOTE_HOST_LABEL)
            || (self.paths.remote_browser() && !self.owns_event_window(caller))
        {
            return Err(stale("remote-window"));
        }
        let protocol = protocol.unwrap_or(BROWSER_PROTOCOL);
        if protocol != BROWSER_PROTOCOL {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("protocol"));
        }
        let mount_id = mount_id.trim();
        if mount_id.is_empty() || mount_id.len() > 128 {
            return Err(policy("mount-id"));
        }
        if let Some(app) = app {
            self.attach_app(app);
        }
        self.ensure_started()?;
        if let Some(app) = app {
            self.ensure_engine(app, db, vault)?;
            self.retry_pending_site_clear(app, db, vault);
        }
        let _ = self.ensure_download();
        let group_id_clean = group_id.map(str::trim).filter(|value| !value.is_empty());
        let transfer_id_clean = transfer_id.map(str::trim).filter(|value| !value.is_empty());

        let (lease_id, epoch, resolved_group_id, binding) = {
            let mut inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            let private = self.paths.private_browser();
            let remote = self.paths.remote_browser();
            if !private && !remote {
                self.ensure_identity_directory(&mut inner)?;
            }
            let (lease, pending_target) = target_lease_or_create(
                &mut inner,
                caller,
                mount_id,
                group_id_clean,
                transfer_id_clean,
            )?;
            let generation = inner.generation.clone();
            let context = if remote {
                if caller != super::service::scopes::remote::LABEL
                    || !self.owns_event_window(caller)
                {
                    return Err(stale("remote-window"));
                }
                BrowserContext {
                    kind: super::identity::BrowserContextKind::Remote,
                    context_id: self
                        .scoped_id()
                        .ok_or_else(|| policy("remote-context"))?
                        .into(),
                    generation: generation.clone(),
                    identity_id: None,
                }
            } else if private {
                let id = self.scoped_id().ok_or_else(|| policy("private-context"))?;
                if caller == MAIN_WINDOW || !self.owns_event_window(caller) {
                    return Err(stale("private-window"));
                }
                BrowserContext {
                    kind: super::identity::BrowserContextKind::Private,
                    context_id: id.into(),
                    generation: generation.clone(),
                    identity_id: None,
                }
            } else {
                let identity_id = {
                    let directory = inner
                        .identity
                        .directory
                        .as_ref()
                        .ok_or_else(|| BrowserError::storage("identity-directory"))?;
                    if let Some(id) = self.scoped_id() {
                        if !directory.identities.iter().any(|i| {
                            i.id == id && i.state == super::identity::IdentityState::Active
                        }) {
                            return Err(policy("identity-disabled"));
                        }
                        id.to_owned()
                    } else {
                        inner
                            .identity
                            .binding_for(caller)
                            .filter(|existing| {
                                existing.lease_id == lease.lease_id
                                    && existing.group_id == lease.group_id
                                    && existing.mount_id == lease.mount_id
                                    && existing.context.kind == BrowserContextKind::Regular
                                    && existing.context.identity_id.as_ref().is_some_and(|id| {
                                        directory.identities.iter().any(|identity| {
                                            identity.id == *id
                                                && identity.state
                                                    == super::identity::IdentityState::Active
                                        })
                                    })
                            })
                            .and_then(|existing| existing.context.identity_id.clone())
                            .unwrap_or_else(|| directory.default_id.clone())
                    }
                };
                BrowserContext::regular(identity_id, generation.clone())
            };
            let binding = BrowserBinding {
                mount_id: lease.mount_id.clone(),
                lease_id: lease.lease_id.clone(),
                epoch: lease.epoch,
                window_label: caller.to_string(),
                group_id: lease.group_id.clone(),
                generation: generation.clone(),
                context,
            };
            inner.identity.set_binding(binding.clone());
            if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
                eprintln!(
                    "[browser-debug] browser_open caller={caller} transfer={:?} pending_target={pending_target} group={}",
                    transfer_id_clean, lease.group_id
                );
            }
            // Deliver notices queued for the first shell that opens.
            let mut notices: Vec<NoticeDelta> = Vec::new();
            notices.extend(std::mem::take(&mut inner.startup_notices));
            if caller == MAIN_WINDOW || !notices.is_empty() {
                notices.extend(std::mem::take(&mut inner.notices_to_main));
            }
            for notice in notices {
                self.push_notice_delta(&mut inner, caller, notice);
            }
            if pending_target {
                self.maybe_commit_for_window(&mut inner, app, caller);
            }
            // Load a page created/deferred before the window mounted.
            self.start_pending_loads(&mut inner, app, &lease.group_id);
            let group_id = lease.group_id.clone();
            let lease_id = lease.lease_id.clone();
            let epoch = lease.epoch;
            // Clone the active tab id so views can be synced.
            let active = inner
                .session
                .group(&group_id)
                .and_then(|group| group.active_tab_id.clone());
            let visible = inner
                .session
                .group(&group_id)
                .and_then(|group| group.layout.clone())
                .is_some_and(|layout| layout.visible && !layout.rect.is_empty());
            if visible {
                if let Some(tab_id) = active {
                    sync_visible_tab(&inner, caller, &group_id, Some(&tab_id));
                }
            }
            (lease_id, epoch, group_id, binding)
        };
        let snapshot = self.build_snapshot(caller).ok_or_else(|| stale("group"))?;
        self.flush();
        let caps = self.caps();
        Ok(BrowserMount {
            pending_handoffs: self.pending_handoffs(caller, &resolved_group_id, &lease_id),
            lease_id,
            epoch,
            group_id: resolved_group_id,
            caps,
            snapshot,
            binding: Some(binding),
        })
    }

    pub(crate) fn browser_snapshot(
        &self,
        caller: &str,
        lease_id: &str,
        epoch: u64,
    ) -> Result<BrowserSnapshot, BrowserError> {
        {
            let inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            validate_lease(&inner.session, caller, lease_id, epoch)?;
        }
        self.build_snapshot(caller).ok_or_else(|| stale("group"))
    }

    pub(crate) fn browser_release(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        caller: &str,
        lease_id: &str,
        epoch: u64,
    ) -> Result<(), BrowserError> {
        let _ = app;
        self.release_lease(caller, lease_id, epoch, None)
            .map(|_| ())
    }

    /// A delayed empty-surface timer can race an incoming merge. Atomically
    /// retire only the still-empty main lease, or keep it as the receiver.
    /// A merge arriving after retirement must wait for a new measurement.
    pub(crate) fn retire_empty_main(
        self: &Arc<Self>,
        lease_id: &str,
        epoch: u64,
        group_id: &str,
    ) -> Result<bool, BrowserError> {
        self.release_lease(MAIN_WINDOW, lease_id, epoch, Some(group_id))
    }

    fn release_lease(
        self: &Arc<Self>,
        caller: &str,
        lease_id: &str,
        epoch: u64,
        empty_group: Option<&str>,
    ) -> Result<bool, BrowserError> {
        let (hide_window, aborted_transfers) = {
            let mut inner = self.lock();
            let Some(pos) = inner
                .session
                .leases
                .iter()
                .position(|lease| lease.lease_id == lease_id)
            else {
                return Ok(false);
            };
            let lease = inner.session.leases[pos].clone();
            if lease.window_label != caller || lease.epoch != epoch {
                return Ok(false);
            }
            if let Some(group_id) = empty_group {
                let available = !inner.down
                    && !inner.exiting
                    && !inner.vault_locked
                    && lease.group_id == group_id
                    && inner.session.group(group_id).is_some_and(|group| {
                        group.kind == GroupKind::Main
                            && group.window_label == caller
                            && group.tabs.is_empty()
                    })
                    && !inner.session.transfers.iter().any(|transfer| {
                        transfer.target_window == caller || transfer.source_window == caller
                    });
                if !available {
                    return Ok(false);
                }
            }
            inner.session.leases.remove(pos);
            inner
                .identity
                .remove_binding_for_lease(caller, &lease.lease_id);
            let still_mounted = inner
                .session
                .leases
                .iter()
                .any(|lease| lease.window_label == caller);
            let mut hide_window = None;
            if !still_mounted {
                if let Some(group) = inner.session.group_mut(&lease.group_id) {
                    group.layout = None;
                }
                hide_window = Some(caller.to_string());
            }
            let aborted: Vec<String> = inner
                .session
                .transfers
                .iter()
                .filter(|transfer| transfer.target_window == caller)
                .map(|transfer| transfer.id.clone())
                .collect();
            (hide_window, aborted)
        };
        if let Some(window) = hide_window {
            let driver = self.lock().driver.clone();
            if let Some(driver) = driver {
                let _ = driver.hide_window_views(&window);
            }
        }
        for transfer_id in aborted_transfers {
            self.rollback_transfer(&transfer_id, "transfer-aborted", None);
        }
        self.flush();
        Ok(true)
    }

    /// Direct `browser_local_grant` command: issue a one-time grant bound to the
    /// real caller window and the current profile generation.
    pub(crate) fn local_grant(
        &self,
        caller: &str,
        path: &str,
        source: &str,
        read_only_reason: Option<&str>,
        request_id: Option<&str>,
    ) -> Result<BrowserLocalGrant, BrowserError> {
        let local = self.local_service();
        let generation = self.lock().generation.clone();
        local.grant(
            path,
            source,
            read_only_reason,
            caller,
            &generation,
            request_id,
        )
    }
}
