//! `browser_request_open` target selection and open-request routing (design
//! §1/§4.2, contract §2).
//!
//! Home/rail and web-link requests pick the main window when it already owns
//! a page group, otherwise the most recently active detached group, otherwise
//! the main window (creating its group). Local HTML requests first reuse an
//! existing tab for the same canonical path + file identity. A local grant is
//! consumed by the receiving window, so when the target window differs from
//! the granting caller, Core rebinds a fresh grant for the target (same
//! profile generation, source and file identity) and places it in that
//! window's `browser://open-request`.

use super::local::{LocalGrantSummary, LocalService};
use super::model::*;
use super::policy::validate_web_url;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::*;
use super::session_ops::{not_found, policy, stale};
use rusqlite::Connection;
use std::sync::Arc;
use tauri::AppHandle;

/// Planning model shared by `request_open` and its tab creation helper.
enum PlannedResource {
    Home,
    Web(String),
    Local {
        grant_id: String,
        summary: LocalGrantSummary,
    },
}

/// Rebind a one-time local grant to the receiving window after re-validating
/// the same profile generation/source/file identity (never widens access).
fn rebind_grant(
    local: &LocalService,
    summary: &LocalGrantSummary,
    target_window: &str,
    generation: &str,
    request_id: &str,
) -> Result<String, BrowserError> {
    if summary.owner_window.starts_with("plugin-") {
        return local.transfer_attachment_grant(
            &summary.grant_id,
            &summary.owner_window,
            target_window,
            request_id,
        );
    }
    let grant = local.grant(
        &summary.path,
        &summary.source,
        summary.read_only_reason.as_deref(),
        target_window,
        generation,
        Some(request_id),
    )?;
    Ok(grant.grant_id)
}

impl BrowserService {
    /// Narrow lifecycle hook for a destroyed caller window: drop replay
    /// entries attributed to that caller label without touching browser
    /// session groups, leases, tabs or target-window cleanup.
    pub(crate) fn invalidate_open_request_caller(&self, caller: &str) {
        let mut inner = self.lock();
        inner.open_requests.retain(|record| record.caller != caller);
    }

    /// Open-browser target selection (design §1/§4.2, contract §2).
    pub(crate) fn request_open(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        request: BrowserOpenRequest,
    ) -> Result<BrowserOpenResult, BrowserError> {
        let _ = (db, vault);
        if let Some(app) = app {
            self.attach_app(app);
        }
        self.ensure_started()?;
        let request_id = request.request_id.trim().to_string();
        if request_id.is_empty()
            || request_id.len() > 128
            || request_id.chars().any(char::is_control)
        {
            return Err(policy("request-id"));
        }
        if request.source.trim().is_empty() || request.source.len() > 128 {
            return Err(policy("source"));
        }
        let fingerprint = super::service::OpenRequestFingerprint::from_resource(&request.resource);
        let operation_id = new_id("op");
        let result = {
            let mut inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            // Drop cached results from another profile generation defensively;
            // generation invalidation also clears the list.
            let generation = inner.generation.clone();
            inner
                .open_requests
                .retain(|record| record.generation == generation);
            // Check the caller-bound replay cache before inspecting the grant,
            // in the same lock as routing: concurrent retries cannot race the
            // one-time attachment handoff. Only an identical payload may
            // replay; a conflicting request id is rejected without touching
            // any grant or browser state.
            if let Some(cached) = inner
                .open_requests
                .iter()
                .find(|record| record.caller == caller && record.request_id == request_id)
            {
                if cached.source == request.source && cached.resource == fingerprint {
                    return Ok(cached.result.clone());
                }
                return Err(policy("request-conflict"));
            }
            let local = match inner.local.as_ref() {
                Some(local) => local.clone(),
                None => {
                    let local = Arc::new(LocalService::new(self.paths.clone()));
                    inner.local = Some(local.clone());
                    local
                }
            };
            let resource = match &request.resource {
                OpenResource::Home if caller.starts_with("plugin-") => {
                    return Err(policy("untrusted-window"));
                }
                OpenResource::Home => PlannedResource::Home,
                OpenResource::Web { url } => {
                    PlannedResource::Web(validate_web_url(url)?.to_string())
                }
                OpenResource::Local { grant_id } => {
                    let summary = local.peek_grant(grant_id, caller)?;
                    if caller.starts_with("plugin-")
                        && (summary.source != "mail-attachment"
                            || summary.request_id.as_deref() != Some(request_id.as_str())
                            || summary.read_only_reason.is_none())
                    {
                        return Err(policy("attachment-handoff-only"));
                    }
                    PlannedResource::Local {
                        grant_id: grant_id.clone(),
                        summary,
                    }
                }
            };
            // While a merge/transfer targets the main window, prefer it even if
            // its group is still empty (the exiting detached window must not
            // keep receiving new opens during the merge).
            let main_has_tabs = inner
                .session
                .main_group()
                .is_some_and(|group| !group.tabs.is_empty())
                || inner
                    .session
                    .transfers
                    .iter()
                    .any(|transfer| transfer.target_window == MAIN_WINDOW);
            let latest_detached = inner
                .session
                .groups
                .iter()
                .filter(|group| group.kind == GroupKind::Detached && !group.tabs.is_empty())
                .max_by_key(|group| group.created_seq)
                .map(|group| group.window_label.clone());
            let (result, target_window) = self.plan_and_apply_open(
                &mut inner,
                caller,
                &request_id,
                &operation_id,
                &resource,
                main_has_tabs,
                latest_detached,
                &local,
            )?;
            inner.open_requests.push(super::service::OpenRequestRecord {
                caller: caller.to_string(),
                request_id: request_id.clone(),
                generation,
                source: request.source.clone(),
                resource: fingerprint,
                target_window,
                result: result.clone(),
            });
            if inner.open_requests.len() > 64 {
                inner.open_requests.remove(0);
            }
            result
        };
        self.flush();
        // R06: load a tab added to an already-mounted target. The claim was
        // recorded in the request mutation above; execution re-validates the
        // tab/owner/lease/nav/route/expiry after that mutation was released.
        {
            let mut inner = self.lock();
            if inner.down {
                inner.session.load_schedule.queue.clear();
            } else {
                #[cfg(test)]
                let defer = inner.session.load_schedule.defer_execution;
                #[cfg(not(test))]
                let defer = false;
                if !defer {
                    self.drain_scheduled_loads(&mut inner, app);
                }
            }
        }
        self.flush();
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_and_apply_open(
        self: &Arc<Self>,
        inner: &mut Inner,
        caller: &str,
        request_id: &str,
        operation_id: &str,
        resource: &PlannedResource,
        main_has_tabs: bool,
        latest_detached: Option<String>,
        local: &Arc<LocalService>,
    ) -> Result<(BrowserOpenResult, String), BrowserError> {
        // Reuse an existing local tab first.
        let existing_local: Option<(String, String, LocalGrantSummary)> = match resource {
            PlannedResource::Local { summary, .. } => inner
                .session
                .find_local_tab(
                    &summary.path,
                    caller
                        .starts_with("plugin-")
                        .then_some(summary.identity_key.as_str()),
                    Some(&summary.source),
                )
                .map(|(window, tab_id)| (window, tab_id, summary.clone())),
            _ => None,
        };
        if let Some((window, tab_id, summary)) = existing_local {
            let group_id = inner
                .session
                .tab_group_id(&tab_id)
                .ok_or_else(|| not_found("tab"))?;
            let event_grant = match resource {
                PlannedResource::Local { grant_id, .. } => {
                    if window.as_str() == caller {
                        grant_id.clone()
                    } else {
                        rebind_grant(local, &summary, &window, &inner.generation, request_id)?
                    }
                }
                _ => String::new(),
            };
            if let Some(group) = inner.session.group_mut(&group_id) {
                group.active_tab_id = Some(tab_id.clone());
            }
            inner.session.touch_active(&group_id, Some(tab_id.clone()));
            let mode = if window.as_str() == MAIN_WINDOW {
                "open"
            } else {
                "focus"
            };
            let disposition = if window.as_str() == MAIN_WINDOW {
                OpenDisposition::Opened
            } else {
                OpenDisposition::Focused
            };
            if window.as_str() != MAIN_WINDOW {
                inner.outbox.push(EmitJob::FocusWindow {
                    window: window.clone(),
                });
            }
            self.push_open_request(
                inner,
                &window,
                OpenRequestEvent {
                    operation_id: operation_id.to_string(),
                    group_id,
                    resource: OpenResource::Local {
                        grant_id: event_grant,
                    },
                    mode: mode.into(),
                },
            );
            return Ok((
                BrowserOpenResult {
                    operation_id: operation_id.to_string(),
                    disposition,
                    tab_id: Some(tab_id),
                },
                window,
            ));
        }

        // Target window selection: main when it has tabs; else latest detached
        // window; else the main window (created when absent).
        let (target_window, target_is_new) = if main_has_tabs {
            (MAIN_WINDOW.to_string(), false)
        } else if let Some(window) = latest_detached {
            (window, false)
        } else {
            (
                MAIN_WINDOW.to_string(),
                inner.session.main_group().is_none(),
            )
        };
        // Transfer the plugin's one-shot attachment capability before creating
        // a group or tab. A stale/expired request cannot alter browser state.
        let attachment_grant = match resource {
            PlannedResource::Local { summary, .. } if caller.starts_with("plugin-") => {
                Some(rebind_grant(
                    local,
                    summary,
                    &target_window,
                    &inner.generation,
                    request_id,
                )?)
            }
            _ => None,
        };
        let existing_target = inner
            .session
            .group_for_window(&target_window)
            .map(|group| group.id.clone());
        let target_group_id = match existing_target {
            Some(id) => id,
            None => {
                let id = new_id("grp");
                let seq = inner.session.next_seq();
                inner.session.groups.push(GroupState {
                    id: id.clone(),
                    window_label: target_window.clone(),
                    kind: if target_window == MAIN_WINDOW {
                        GroupKind::Main
                    } else {
                        GroupKind::Detached
                    },
                    active_tab_id: None,
                    tabs: Vec::new(),
                    created_seq: seq,
                    layout: None,
                });
                inner.session.last_active_group = Some(id.clone());
                id
            }
        };
        let target_was_empty = inner
            .session
            .group(&target_group_id)
            .is_some_and(|group| group.tabs.is_empty());
        let mode = if target_window == MAIN_WINDOW {
            "open"
        } else {
            "focus"
        };
        let disposition = if target_window == MAIN_WINDOW {
            OpenDisposition::Opened
        } else {
            OpenDisposition::Focused
        };
        let mut changed = false;
        let tab_id: Option<String>;
        let resource_for_event = match resource {
            PlannedResource::Home => {
                let transfer_pending = inner.session.transfers.iter().any(|transfer| {
                    transfer.target_window == target_window
                        && transfer.target_group_id == target_group_id
                });
                if target_was_empty && !transfer_pending {
                    let mut tab = TabState::placeholder();
                    tab.id = new_id("tab");
                    if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
                        eprintln!(
                            "[browser-debug] placeholder reason=home caller={caller} group={target_group_id} tab={}",
                            tab.id
                        );
                    }
                    let group = inner
                        .session
                        .group_mut(&target_group_id)
                        .ok_or_else(|| stale("group"))?;
                    group.active_tab_id = Some(tab.id.clone());
                    group.tabs.push(tab);
                    tab_id = Some(
                        inner
                            .session
                            .group(&target_group_id)
                            .and_then(|group| group.active_tab_id.clone())
                            .unwrap_or_default(),
                    );
                    changed = true;
                } else if target_was_empty {
                    // A merge/transfer is about to populate this empty target
                    // group; do not create a placeholder that would survive as
                    // an extra blank tab beside the incoming pages.
                    tab_id = None;
                } else {
                    tab_id = inner
                        .session
                        .group(&target_group_id)
                        .and_then(|group| group.active_tab_id.clone());
                }
                OpenResource::Home
            }
            PlannedResource::Web(url) => {
                let mut tab = TabState::web(
                    Some(url.clone()),
                    String::new(),
                    TabPhase::Loading,
                    false,
                    1.0,
                );
                tab.id = new_id("tab");
                tab.begin_navigation(Some("GET".to_string()));
                tab.pending_url = Some(url.clone());
                tab_id = Some(tab.id.clone());
                let group = inner
                    .session
                    .group_mut(&target_group_id)
                    .ok_or_else(|| stale("group"))?;
                group.active_tab_id = Some(tab.id.clone());
                group.tabs.push(tab);
                changed = true;
                OpenResource::Web { url: url.clone() }
            }
            PlannedResource::Local { grant_id, summary } => {
                let mut tab = TabState::web(None, String::new(), TabPhase::Deferred, false, 1.0);
                tab.id = new_id("tab");
                tab.kind = TabKind::Local;
                tab.title = summary.name.clone();
                tab.local = Some(LocalTabState {
                    path: summary.path.clone(),
                    name: summary.name.clone(),
                    read_only_reason: summary.read_only_reason.clone(),
                    allow_scripts: true,
                    allow_network: false,
                    preview: None,
                    needs_open: true,
                    document_generation: 0,
                    source: summary.source.clone(),
                    proxy_mode: None,
                    canonical_path: summary.path.clone(),
                    identity_key: Some(summary.identity_key.clone()),
                });
                tab_id = Some(tab.id.clone());
                let group = inner
                    .session
                    .group_mut(&target_group_id)
                    .ok_or_else(|| stale("group"))?;
                group.active_tab_id = Some(tab.id.clone());
                group.tabs.push(tab);
                changed = true;
                let event_grant = if let Some(grant) = attachment_grant {
                    grant
                } else if target_window == caller {
                    grant_id.clone()
                } else {
                    rebind_grant(
                        local,
                        summary,
                        &target_window,
                        &inner.generation,
                        request_id,
                    )?
                };
                OpenResource::Local {
                    grant_id: event_grant,
                }
            }
        };
        if changed {
            inner.session.touch_active(&target_group_id, tab_id.clone());
            inner.session.bump();
            self.push_snapshot(inner, &target_window);
        }
        if target_window != MAIN_WINDOW {
            inner.outbox.push(EmitJob::FocusWindow {
                window: target_window.clone(),
            });
        }
        self.push_open_request(
            inner,
            &target_window,
            OpenRequestEvent {
                operation_id: operation_id.to_string(),
                group_id: target_group_id.clone(),
                resource: resource_for_event,
                mode: mode.into(),
            },
        );
        if changed {
            self.persist_checkpoint(inner, &target_window);
        }
        if matches!(resource, PlannedResource::Web(_)) {
            if let Some(tab_id) = tab_id.as_deref() {
                self.schedule_open_load(
                    inner,
                    &target_group_id,
                    &target_window,
                    tab_id,
                    request_id,
                    operation_id,
                    caller,
                );
            }
        }
        let _ = target_is_new;
        Ok((
            BrowserOpenResult {
                operation_id: operation_id.to_string(),
                disposition,
                tab_id,
            },
            target_window,
        ))
    }
}
