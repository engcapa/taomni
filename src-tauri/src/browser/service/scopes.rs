//! The profile supervises independent browser services. Neither an IPC JSON
//! identity field nor a renderer-supplied group ID selects an existing store.
use super::*;
use crate::browser::identity::{self, BrowserBinding, IdentityActivateResult, IdentityState};
use std::collections::HashMap;
use std::sync::RwLock;

mod exit;
mod lifecycle;
pub(in crate::browser) mod module_access;
pub(crate) mod privacy;
mod private;
#[cfg(test)]
mod private_tests;
pub(crate) mod projects;
mod proxy_editor;
mod proxy_review;
mod regular_exit;
pub(crate) mod remote;
mod routing;
mod startup;
pub(crate) use lifecycle::IdentityImpact;
pub(crate) use private::{PrivateEnd, PrivateReview};
pub(crate) use routing::{RouteChoice, RouteNotice};
type Owners = Arc<RwLock<HashMap<String, String>>>;
pub(super) struct Scope {
    id: String,
    owners: Owners,
}

impl BrowserService {
    pub(crate) fn scoped_id(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.id.as_str())
    }
    pub(crate) fn owns_event_window(&self, label: &str) -> bool {
        self.scope.as_ref().is_none_or(|scope| {
            scope
                .owners
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(label)
                == Some(&scope.id)
        })
    }
}

#[derive(Default)]
struct Registry {
    clear: Option<privacy::Slot>,
    exit: Option<exit::Batch>,
    shutting_down: bool,
    private_id: Option<String>,
    private_owner_guard: Option<std::fs::File>,
    private_cleanup_pending: bool,
    routing: routing::RoutingState,
    module_access: taomni_browser_routing::module_grants::Book,
    lifecycle: lifecycle::LifecycleState,
    proxy_reviews: taomni_browser_routing::change_review::ReviewBook,
    startup: Option<startup::Boot>,
    services: HashMap<String, Arc<BrowserService>>,
    generation: String,
    vault_locked: bool,
}

pub(crate) struct BrowserRuntime {
    pub(crate) paths: ProfilePaths,
    registry: Mutex<Registry>,
    owners: Owners,
    directory_gate: Arc<Mutex<()>>,
    transition: Mutex<()>,
    proxy_editor: crate::proxy::editor::BookOwner,
}

impl BrowserRuntime {
    #[cfg(test)]
    pub(crate) fn new(paths: ProfilePaths, generation: String) -> Self {
        Self::with_editor_book(paths, generation, Default::default())
    }

    pub(crate) fn with_editor_book(
        paths: ProfilePaths,
        generation: String,
        proxy_editor: crate::proxy::editor::BookOwner,
    ) -> Self {
        let private_cleanup_pending = private::sweep_abandoned(&paths).is_err();
        if private_cleanup_pending {
            tracing::warn!(
                detail = "private-cleanup-pending",
                "Private browser cleanup could not be completed"
            );
        }
        Self {
            paths,
            registry: Mutex::new(Registry {
                generation,
                private_cleanup_pending,
                ..Default::default()
            }),
            owners: Default::default(),
            directory_gate: Default::default(),
            transition: Mutex::new(()),
            proxy_editor,
        }
    }
    fn scope(&self, id: &str) -> Result<Arc<BrowserService>, BrowserError> {
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if reg.shutting_down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        if let Some(service) = reg.services.get(id) {
            return Ok(service.clone());
        }
        let paths = identity::storage::scoped_paths(&self.paths, id)?;
        let mut service = BrowserService::new(paths, reg.generation.clone());
        service.scope = Some(Scope {
            id: id.to_owned(),
            owners: self.owners.clone(),
        });
        service.directory_gate = self.directory_gate.clone();
        if reg.vault_locked {
            service
                .inner
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .vault_locked = true;
        }
        let service = Arc::new(service);
        reg.services.insert(id.to_owned(), service.clone());
        Ok(service)
    }
    fn selected(&self, label: &str) -> Option<String> {
        self.owners
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(label)
            .cloned()
    }
    pub(crate) fn all_services(&self) -> Vec<Arc<BrowserService>> {
        self.registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services
            .values()
            .cloned()
            .collect()
    }
    pub(crate) fn peek_for(&self, label: &str) -> Option<Arc<BrowserService>> {
        let label = if label.starts_with("plugin-") {
            MAIN_WINDOW
        } else {
            label
        };
        if let Some(id) = self.selected(label) {
            return self
                .registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .services
                .get(&id)
                .cloned();
        }
        if !is_detached_label(label) {
            return None;
        }
        // An actual pending Core transfer owns a newly created native shell.
        // Backend-issued labels, not renderer-supplied group/tab IDs, select it.
        self.all_services().into_iter().find(|s| {
            let inner = s.lock();
            inner
                .session
                .transfers
                .iter()
                .any(|t| t.target_window == label)
                || inner.session.group_for_window(label).is_some()
        })
    }
    pub(crate) fn forget_window(&self, label: &str) {
        if is_detached_label(label) && !self.release_private_window(label) {
            self.owners
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(label);
        }
    }
    pub(crate) fn peek_service(&self) -> Option<Arc<BrowserService>> {
        self.peek_for(MAIN_WINDOW)
    }
    pub(crate) fn service_for(&self, label: &str) -> Result<Arc<BrowserService>, BrowserError> {
        if !is_trusted_shell_label(label) {
            return Err(BrowserError::stale_owner("window"));
        }
        let label = if label.starts_with("plugin-") {
            MAIN_WINDOW
        } else {
            label
        };
        if let Some(s) = self.peek_for(label) {
            self.owners
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .entry(label.to_owned())
                .or_insert_with(|| s.scoped_id().unwrap().to_owned());
            return Ok(s);
        }
        if label != MAIN_WINDOW {
            return Err(BrowserError::stale_owner("identity-window"));
        }
        let directory = {
            let _guard = self
                .directory_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            identity::directory::load_or_create(&self.paths)?
        };
        let id = directory
            .last_regular_id
            .filter(|id| {
                directory
                    .identities
                    .iter()
                    .any(|i| &i.id == id && i.state == IdentityState::Active)
            })
            .unwrap_or(directory.default_id);
        if !directory
            .identities
            .iter()
            .any(|i| i.id == id && i.state == IdentityState::Active)
        {
            return Err(BrowserError::unavailable("identity-disabled"));
        }
        let s = self.scope(&id)?;
        let selected = self
            .owners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .entry(label.into())
            .or_insert(id)
            .clone();
        if Some(selected.as_str()) == s.scoped_id() {
            Ok(s)
        } else {
            self.scope(&selected)
        }
    }
    pub(crate) fn current_generation(&self) -> String {
        self.registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
            .clone()
    }
    pub(crate) fn sync_generation(&self) -> String {
        let Some(n) = read_profile_generation(&self.paths.data) else {
            return self.current_generation();
        };
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let old = {
            let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            if reg.generation == n {
                return n;
            }
            reg.generation = n.clone();
            reg.exit = None;
            reg.clear = None;
            reg.shutting_down = false;
            reg.routing = Default::default();
            reg.module_access = Default::default();
            reg.lifecycle = Default::default();
            self.proxy_editor.clear();
            reg.proxy_reviews = Default::default();
            reg.startup = None;
            self.owners
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            reg.private_id = None;
            reg.private_owner_guard = None;
            std::mem::take(&mut reg.services)
        };
        for service in old.into_values() {
            service.invalidate_generation(&n);
        }
        n
    }
    pub(crate) fn open_window(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        label: &str,
        mount: &str,
        group: Option<&str>,
        transfer: Option<&str>,
        protocol: Option<u32>,
    ) -> Result<BrowserMount, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let service = self.service_for(label)?;
        let mounted =
            service.browser_open(app, db, vault, label, mount, group, transfer, protocol)?;
        if label == MAIN_WINDOW && transfer.is_none() {
            let id = service
                .scoped_id()
                .ok_or_else(|| BrowserError::unavailable("identity-context"))?;
            let mode = service.identity_list()?.startup;
            self.registry
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .startup
                .get_or_insert_with(|| startup::Boot {
                    id: id.into(),
                    mode,
                    done: false,
                });
        }
        Ok(mounted)
    }
    pub(crate) fn apply_directory(
        &self,
        app: Option<&AppHandle>,
        caller: &str,
        request: &str,
        revision: u64,
        action: identity::IdentityAction,
    ) -> Result<identity::IdentityApplyResult, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        // Never let a directory-only mutation silently orphan an active
        // context. Destructive changes need a Core impact ticket.
        if matches!(
            action,
            identity::IdentityAction::Disable { .. } | identity::IdentityAction::Delete { .. }
        ) {
            return Err(BrowserError::policy_denied(
                "identity-confirmation-required",
            ));
        }
        let owner = self.service_for(caller)?;
        let result = owner.identity_apply(app, caller, request, revision, action)?;
        if result.accepted {
            self.notify_catalog(result.directory.revision);
        }
        Ok(result)
    }
    fn notify_catalog(&self, revision: u64) {
        for s in self.all_services() {
            let mut i = s.lock();
            i.identity.directory = None;
            let windows = i.identity.bindings.keys().cloned().collect::<Vec<_>>();
            for window in windows {
                i.outbox.push(EmitJob::IdentityChange { window, revision });
            }
            drop(i);
            s.flush();
        }
    }
    pub(crate) fn retire_empty_main(
        &self,
        lease: &str,
        epoch: u64,
        group: &str,
    ) -> Result<bool, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let Some(service) = self.peek_for(MAIN_WINDOW) else {
            return Ok(false);
        };
        let released = service.retire_empty_main(lease, epoch, group)?;
        if released {
            let _registry = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            self.proxy_editor.clear();
        }
        Ok(released)
    }

    pub(crate) fn release_window(
        &self,
        app: Option<&AppHandle>,
        label: &str,
        lease: &str,
        epoch: u64,
    ) -> Result<(), BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(service) = self.peek_for(label) {
            let owned =
                label == MAIN_WINDOW
                    && service.lock().session.leases.iter().any(|l| {
                        l.window_label == label && l.lease_id == lease && l.epoch == epoch
                    });
            service.browser_release(app, label, lease, epoch)?;
            if owned {
                let _registry = self.registry.lock().unwrap_or_else(|e| e.into_inner());
                self.proxy_editor.clear();
            }
        }
        Ok(())
    }
    fn remember_regular(&self, id: &str) -> Result<(), BrowserError> {
        let _guard = self
            .directory_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut catalog = identity::directory::load_or_create(&self.paths)?;
        if !catalog
            .identities
            .iter()
            .any(|i| i.id == id && i.state == IdentityState::Active)
        {
            return Err(BrowserError::policy_denied("identity-disabled"));
        }
        catalog.last_regular_id = Some(id.to_owned());
        identity::storage::write_directory_file(&self.paths, &catalog)
    }
    pub(crate) fn activate(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        request: &str,
        id: &str,
        mount: &str,
    ) -> Result<IdentityActivateResult, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        self.activate_locked(app, db, vault, caller, request, id, mount)
    }
    fn activate_locked(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        request: &str,
        id: &str,
        mount: &str,
    ) -> Result<IdentityActivateResult, BrowserError> {
        let request = identity::validate_request_id(request)?;
        let source = self.service_for(caller)?;
        let prior: BrowserBinding = {
            let i = source.lock();
            if i.down || i.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            let binding = i
                .identity
                .binding_for(caller)
                .filter(|b| {
                    b.mount_id == mount
                        && i.session
                            .active_lease_for(caller)
                            .is_some_and(|l| l.lease_id == b.lease_id && l.epoch == b.epoch)
                })
                .cloned()
                .ok_or_else(|| BrowserError::stale_owner("mount"))?;
            if let Some(c) = i.identity.cached_activation(caller, &request)
                && c.binding == binding
                && c.binding.context.identity_id.as_deref() == Some(id)
            {
                return Ok(c);
            }
            binding
        };
        if prior.context.identity_id.as_deref() == Some(id) {
            return source.identity_activate(app, caller, &request, id, mount);
        }
        if caller != MAIN_WINDOW {
            return Err(
                BrowserError::new(ErrorCode::PolicyDenied, false).detail("detached-identity-fixed")
            );
        }
        let listing = source.identity_list()?;
        if !listing.identities.iter().any(|entry| entry.id == id) {
            return Err(BrowserError::new(ErrorCode::NotFound, false)
                .detail("identity")
                .request(&request));
        }
        if !listing
            .identities
            .iter()
            .any(|entry| entry.id == id && entry.state == IdentityState::Active)
        {
            return Err(
                BrowserError::new(ErrorCode::PolicyDenied, false).detail("identity-disabled")
            );
        }
        {
            let _registry = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            self.proxy_editor.clear();
        }
        let target = self.scope(id)?;
        // Existing inactive target groups have no layout; mounting does not
        // show their physical views before ownership is committed.
        let opened = target.browser_open(app, db, vault, caller, mount, None, None, None)?;
        let result = (|| {
            let binding = opened
                .binding
                .clone()
                .ok_or_else(|| BrowserError::stale_owner("binding"))?;
            if binding.context.identity_id.as_deref() != Some(id) {
                return Err(BrowserError::stale_owner("identity"));
            }
            let driver = {
                let i = source.lock();
                if i.identity.binding_for(caller) != Some(&prior) || i.down || i.exiting {
                    return Err(BrowserError::stale_owner("lease"));
                }
                i.driver.clone()
            };
            self.remember_regular(id)?;
            if let Some(driver) = driver
                && let Err(error) = driver.hide_window_views(caller)
            {
                if let Some(prior) = prior.context.identity_id.as_deref() {
                    let _ = self.remember_regular(prior);
                }
                return Err(error);
            }
            {
                let mut i = source.lock();
                if i.identity.binding_for(caller) != Some(&prior) || i.down || i.exiting {
                    return Err(BrowserError::stale_owner("lease"));
                }
                i.session.leases.retain(|l| l.lease_id != prior.lease_id);
                i.identity.remove_binding_for_lease(caller, &prior.lease_id);
                if let Some(g) = i.session.group_mut(&prior.group_id) {
                    g.layout = None;
                }
                self.owners
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(caller.to_owned(), id.to_owned());
            }
            let result = IdentityActivateResult {
                request_id: request.clone(),
                binding,
                snapshot: opened.snapshot.clone(),
            };
            target
                .lock()
                .identity
                .remember_activation(caller, &request, result.clone());
            Ok(result)
        })();
        if result.is_err() {
            let _ = target.browser_release(app, caller, &opened.lease_id, opened.epoch);
        }
        result
    }
    /// Directory mutation and scoped actors are held only during the logical
    /// snapshot; archive packing and transport never happen under these locks.
    pub(crate) fn portable_snapshot(
        &self,
        history: bool,
    ) -> Result<Option<taomni_browser_routing::portable::Profile>, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let reg = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        let mut entries = reg.services.values().cloned().collect::<Vec<_>>();
        entries.sort_by(|a, b| a.scoped_id().cmp(&b.scoped_id()));
        let _guards = entries.iter().map(|s| s.lock()).collect::<Vec<_>>();
        let _catalog = self
            .directory_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        crate::browser::portable_backup::export(&self.paths, history)
    }
    pub(crate) fn shutdown(&self, app: &AppHandle) {
        self.finalize_private_windows();
        for s in self.all_services() {
            s.shutdown(app);
        }
    }
    pub(crate) fn on_vault_locked(&self) {
        let services = {
            let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            r.vault_locked = true;
            self.proxy_editor.clear();
            r.services.values().cloned().collect::<Vec<_>>()
        };
        for s in services {
            s.on_vault_locked();
        }
    }
    pub(crate) fn on_vault_unlocked(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        let services = {
            let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            r.vault_locked = false;
            r.services.values().cloned().collect::<Vec<_>>()
        };
        for s in services {
            s.on_vault_unlocked(db, vault, app);
        }
    }
    pub(crate) fn on_app_proxy_changed(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        for s in self.all_services() {
            s.on_app_proxy_changed(db, vault, app);
        }
    }
}

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;
