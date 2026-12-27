//! Preflight destructive identity changes against a real, scoped service.
//! Only the counts and opaque token leave Core. The approval is one-time,
//! caller-, revision-, identity- and live-resource-bound.
use super::*;
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityImpact {
    pub token: String,
    pub windows: usize,
    pub tabs: usize,
    pub address_drafts: usize,
    pub local_documents: usize,
    pub unfinished_downloads: usize,
    pub guarded_pages: usize,
    pub leave_state: String,
    pub rules: usize,
    pub must_switch: bool,
    pub can_commit: bool,
}
#[derive(PartialEq, Eq, Clone)]
struct Live {
    windows: Vec<String>,
    tabs: Vec<String>,
    drafts: Vec<String>,
    local: usize,
    leave: String,
    guarded: Vec<String>,
    downloads: Vec<(String, String)>,
    offers: Vec<String>,
    transfers: Vec<String>,
    rules: usize,
}
#[derive(Clone)]
struct Ticket {
    token: String,
    caller: String,
    id: String,
    op: String,
    revision: u64,
    live: Live,
    at: Instant,
}
#[derive(Default)]
pub(super) struct LifecycleState {
    tickets: VecDeque<Ticket>,
    done: VecDeque<(String, String, identity::IdentityApplyResult)>,
}
fn impact_data(
    service: &Arc<BrowserService>,
    dir: &identity::IdentityDirectorySnapshot,
) -> Result<Live, BrowserError> {
    let d = service.ensure_download()?;
    let (tasks, offers, _) = d.snapshot();
    let i = service.lock();
    let transport = crate::browser::view_transport::inner_transport(service, &i);
    let frozen = BrowserService::rebuild_frozen_tabs(&i, transport.as_ref());
    let probe = crate::browser::close_guard::probe_leave_for(transport.as_ref(), &frozen);
    let mut guarded = probe
        .items
        .into_iter()
        .map(|i| i.tab_id)
        .collect::<Vec<_>>();
    guarded.sort();
    guarded.extend(probe.unknown_ids);
    guarded.sort();
    guarded.dedup();
    let leave = probe.state.as_str().to_owned();
    let mut windows = i
        .session
        .leases
        .iter()
        .map(|l| format!("{}:{}:{}", l.window_label, l.epoch, l.lease_id))
        .collect::<Vec<_>>();
    let mut tabs = Vec::new();
    let mut drafts = Vec::new();
    let mut local = 0;
    for group in &i.session.groups {
        for t in &group.tabs {
            tabs.push(format!("{}:{}:{}", group.id, t.id, t.nav_id));
            if i.address_drafts.contains(&t.id) {
                drafts.push(t.id.clone())
            }
            if t.kind == TabKind::Local
                && t.local
                    .as_ref()
                    .is_none_or(|doc| doc.read_only_reason.is_none())
            {
                local += 1
            }
        }
    }
    let mut downloads = tasks
        .into_iter()
        .filter(|t| !matches!(t.state, DownloadState::Completed | DownloadState::Cancelled))
        .map(|t| (t.id, format!("{:?}", t.state)))
        .collect::<Vec<_>>();
    let mut offers = offers.into_iter().map(|o| o.offer_id).collect::<Vec<_>>();
    let mut transfers = i
        .session
        .transfers
        .iter()
        .map(|t| t.id.clone())
        .collect::<Vec<_>>();
    windows.sort();
    tabs.sort();
    drafts.sort();
    downloads.sort();
    offers.sort();
    transfers.sort();
    let rules = dir
        .rules
        .iter()
        .filter(|r| Some(r.identity_id.as_str()) == service.scoped_id())
        .count();
    Ok(Live {
        windows,
        tabs,
        drafts,
        local,
        guarded,
        leave,
        downloads,
        offers,
        transfers,
        rules,
    })
}
impl BrowserRuntime {
    pub(crate) fn impact(
        &self,
        caller: &str,
        id: &str,
        op: &str,
    ) -> Result<IdentityImpact, BrowserError> {
        if !matches!(op, "disable" | "delete") {
            return Err(BrowserError::policy_denied("identity-impact-operation"));
        }
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let owner = self.service_for(caller)?;
        let dir = owner.identity_list()?;
        let entry = dir
            .identities
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| BrowserError::new(ErrorCode::NotFound, false).detail("identity"))?;
        let target = self.scope(id)?;
        let live = impact_data(&target, &dir)?;
        let must_switch = self.selected(MAIN_WINDOW).as_deref() == Some(id) || entry.is_default;
        let token = identity::new_id("impact");
        let impact = IdentityImpact {
            token: token.clone(),
            windows: live.windows.len(),
            tabs: live.tabs.len(),
            address_drafts: live.drafts.len(),
            local_documents: live.local,
            guarded_pages: live.guarded.len(),
            leave_state: live.leave.clone(),
            unfinished_downloads: live.downloads.len() + live.offers.len(),
            rules: live.rules,
            must_switch,
            can_commit: !must_switch
                && live.windows.is_empty()
                && live.local == 0
                && live.transfers.is_empty()
                && dir
                    .identities
                    .iter()
                    .any(|i| i.id != id && i.state == IdentityState::Active),
        };
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let tickets = &mut reg.lifecycle.tickets;
        tickets.retain(|t| {
            t.at.elapsed() < Duration::from_secs(120) && !(t.caller == caller && t.id == id)
        });
        if tickets.len() >= 32 {
            tickets.pop_front();
        }
        tickets.push_back(Ticket {
            token,
            caller: caller.into(),
            id: id.into(),
            op: op.into(),
            revision: dir.revision,
            live,
            at: Instant::now(),
        });
        Ok(impact)
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_authorized(
        &self,
        app: Option<&AppHandle>,
        caller: &str,
        request: &str,
        revision: u64,
        action: identity::IdentityAction,
        token: Option<&str>,
    ) -> Result<identity::IdentityApplyResult, BrowserError> {
        let (id, op) = match &action {
            identity::IdentityAction::Disable { identity_id } => (identity_id.clone(), "disable"),
            identity::IdentityAction::Delete { identity_id, .. } => (identity_id.clone(), "delete"),
            _ => return self.apply_directory(app, caller, request, revision, action),
        };
        identity::validate_request_id(request)?;
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = {
            let reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, _, prior)) = reg
                .lifecycle
                .done
                .iter()
                .find(|(c, r, _)| c == caller && r == request)
            {
                return Ok(prior.clone());
            }
            reg.lifecycle
                .tickets
                .iter()
                .find(|t| {
                    Some(t.token.as_str()) == token
                        && t.id == id
                        && t.op == op
                        && t.caller == caller
                        && t.revision == revision
                        && t.at.elapsed() < Duration::from_secs(120)
                })
                .cloned()
                .ok_or_else(|| BrowserError::policy_denied("identity-confirmation-required"))?
        };
        let owner = self.service_for(caller)?;
        let dir = owner.identity_list()?;
        if dir.revision != revision {
            return Ok(identity::IdentityApplyResult {
                accepted: false,
                conflict: true,
                request_id: request.into(),
                directory: dir,
            });
        }
        if self.selected(MAIN_WINDOW).as_deref() == Some(id.as_str()) || dir.default_id == id {
            return Err(BrowserError::policy_denied(
                "identity-switch-or-default-first",
            ));
        }
        let target = self.scope(&id)?;
        let live = impact_data(&target, &dir)?;
        if live != ticket.live {
            return Err(BrowserError::stale_owner("identity-impact-changed"));
        }
        if live.local != 0 || !live.transfers.is_empty() {
            return Err(BrowserError::policy_denied("identity-finish-edits-first"));
        }
        // A form remaining in a detached shell can only be closed through its
        // existing trusted leave protocol. Never silently destroy that window.
        if !live.windows.is_empty() {
            return Err(BrowserError::policy_denied("identity-close-windows-first"));
        }
        {
            let i = target.lock();
            if i.exiting || i.down {
                return Err(BrowserError::unavailable("identity-retiring"));
            }
        }
        // Stop admission, pause/flush the real workers, and retain a local
        // checkpoint. Deliberate re-enable will not resume network I/O.
        target.lock().exiting = true;
        if target
            .ensure_download()
            .and_then(|d| d.prepare_exit())
            .is_err()
            || target.prepare_exit_inner().is_err()
        {
            target.lock().exiting = false;
            return Err(BrowserError::storage("identity-pause-retry"));
        }
        let result = match owner.identity_apply(app, caller, request, revision, action) {
            Ok(r) if r.accepted => r,
            Ok(r) => {
                target.lock().exiting = false;
                return Ok(r);
            }
            Err(e) => {
                target.lock().exiting = false;
                return Err(e);
            }
        };
        let manager = target.lock().download.clone();
        let protected = manager.as_ref().is_some_and(|d| {
            d.user_target_under(&crate::browser::paths::browser_dir(&target.paths))
        });
        target.retire_service();
        {
            let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            reg.services.remove(&id);
            reg.module_access.invalidate_identity(&id);
            reg.lifecycle.tickets.retain(|t| t.id != id);
        }
        self.owners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, v| v != &id);
        if op == "delete" {
            let _ = self.cleanup_id(app, &id, protected);
        }
        let mut result = result;
        owner.lock().identity.directory = None;
        result.directory = owner.identity_list()?;
        self.notify_catalog(result.directory.revision);
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let done = &mut reg.lifecycle.done;
        if done.len() >= 256 {
            done.pop_front();
        }
        done.push_back((caller.into(), request.into(), result.clone()));
        Ok(result)
    }
    pub(crate) fn retry_cleanup(
        &self,
        app: Option<&AppHandle>,
        caller: &str,
        id: &str,
    ) -> Result<identity::IdentityDirectorySnapshot, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let owner = self.service_for(caller)?;
        let list = owner.identity_list()?;
        if !list.cleanup_pending.iter().any(|key| key == id) {
            return Err(BrowserError::new(ErrorCode::NotFound, false).detail("identity-cleanup"));
        }
        self.cleanup_id(app, id, false)?;
        owner.lock().identity.directory = None;
        let list = owner.identity_list()?;
        self.notify_catalog(list.revision);
        Ok(list)
    }
    fn cleanup_id(
        &self,
        app: Option<&AppHandle>,
        id: &str,
        protected: bool,
    ) -> Result<(), BrowserError> {
        identity::storage::safe_identity_id(id)?;
        // The profile ledger survives removal of the identity's directory.
        // Revoke even when a user file prevents filesystem cleanup. A failed
        // write keeps the durable pending marker for the same retry path.
        self.purge_identity_grants(id)?;
        if protected {
            return Err(BrowserError::storage("identity-cleanup-user-file"));
        }
        let root = identity::storage::identities_root(&self.paths).join(id);
        let mut scoped = self.paths.clone();
        scoped.browser_partition = Some(root.clone());
        let exists = crate::browser::paths::ensure_beneath(&self.paths.data, &root, false)?;
        if exists {
            if !only_managed_names(&root)? {
                return Err(BrowserError::storage("identity-cleanup-unowned"));
            }
            let probe = Arc::new(BrowserService::new(
                scoped.clone(),
                self.current_generation(),
            ));
            let d = probe.ensure_download()?;
            if d.user_target_under(&root) {
                return Err(BrowserError::storage("identity-cleanup-user-file"));
            }
            d.prepare_exit()?;
            for task in d.snapshot().0 {
                if !matches!(
                    task.state,
                    DownloadState::Completed | DownloadState::Cancelled
                ) {
                    d.cancel(&task.id)?;
                }
            }
            drop(d);
            probe.retire_service();
        }
        if let Some(app) = app {
            // An idle store still exists on WK even where cookies are not path-addressable.
            let driver = Driver::new(scoped.clone());
            driver.attach(app.clone(), Arc::new(|_, _| {}));
            driver.clear_site_data()?;
        } else if exists {
            crate::browser::platform::site::SitePaths::for_profile(&scoped).remove()?;
        }
        if exists && crate::browser::paths::ensure_beneath(&self.paths.data, &root, false)? {
            std::fs::remove_dir_all(&root)
                .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
        }
        let _catalog = self
            .directory_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dir = identity::directory::load_or_create(&self.paths)?;
        if dir.identities.iter().any(|e| e.id == id) {
            return Err(BrowserError::stale_owner("identity-cleanup"));
        }
        dir.cleanup_pending.retain(|x| x != id);
        dir.revision = dir.revision.saturating_add(1);
        identity::storage::write_directory_file(&self.paths, &dir)
    }
}
fn only_managed_names(root: &Path) -> Result<bool, BrowserError> {
    use crate::plugin::data_contract::is_link;
    let entries =
        std::fs::read_dir(root).map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
    for entry in entries {
        let entry = entry.map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
        let m = std::fs::symlink_metadata(entry.path())
            .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
        if is_link(&m) {
            return Ok(false);
        }
        let n = entry.file_name();
        let n = n.to_str().unwrap_or_default();
        if !((m.is_dir() && matches!(n, "sites" | "private"))
            || (m.is_file()
                && matches!(
                    n,
                    "settings.sqlite"
                        | "settings.sqlite-wal"
                        | "settings.sqlite-shm"
                        | "settings.sqlite-journal"
                )))
        {
            return Ok(false);
        }
    }
    let private = root.join("private");
    if private.is_dir() {
        for entry in std::fs::read_dir(&private)
            .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?
        {
            let e = entry.map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
            let n = e.file_name();
            let n = n.to_str().unwrap_or_default();
            let m = std::fs::symlink_metadata(e.path())
                .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
            if is_link(&m)
                || !((m.is_dir() && n == "downloads")
                    || (m.is_file()
                        && matches!(
                            n,
                            "key"
                                | "browsing.sqlite"
                                | "browsing.sqlite-wal"
                                | "browsing.sqlite-shm"
                                | "browsing.sqlite-journal"
                        )))
            {
                return Ok(false);
            }
        }
    }
    let downloads = private.join("downloads");
    if downloads.is_dir() {
        for entry in std::fs::read_dir(&downloads)
            .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?
        {
            let e = entry.map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
            let name = e.file_name();
            let name = name.to_str().unwrap_or_default();
            let m = std::fs::symlink_metadata(e.path())
                .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
            if is_link(&m) {
                return Ok(false);
            }
            if m.is_file() && name == "tasks.json" {
                continue;
            }
            // Corrupt/foreign logs cannot establish ownership of any saved target. Preserve for explicit repair.
            if !m.is_dir() || name != "engine" {
                return Ok(false);
            }
            for e in std::fs::read_dir(e.path())
                .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?
            {
                let e = e.map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
                let m = std::fs::symlink_metadata(e.path())
                    .map_err(|_| BrowserError::storage("identity-cleanup-retry"))?;
                let n = e.file_name();
                if !m.is_file()
                    || is_link(&m)
                    || !n
                        .to_str()
                        .and_then(|n| n.strip_suffix(".part"))
                        .is_some_and(crate::browser::download::engine::valid_transfer_id)
                {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}
