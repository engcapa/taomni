//! One profile's offline HTML documents. A window lease identifies the native
//! instance, even if another window reuses its label. The caller authenticates
//! the WebView origin and derives the label instead of accepting it over IPC.
//!
//! Lock order is lifecycle -> profile -> token index. File I/O happens outside
//! the lifecycle lock, followed by a check of the original lease and document.
use super::{
    LocalSource, PreviewAccessError,
    access::{VerifiedGrant, new_token, stale, validate_owner_window},
    live::Document,
    policy,
    service::{Registry, Scope},
};
use crate::viewer::temporary::TempViewer;
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, MutexGuard},
};

pub(crate) mod exit;
mod focus;
pub(crate) mod mail;
mod open;
mod permissions;
pub(crate) use focus::Version;
pub(crate) use permissions::Permissions;
mod transfer;
pub(crate) use transfer::{DetachedGroup, PendingDocument};
mod vault;
pub(crate) use vault::VaultStatus;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, PreviewAccessError>;
pub(crate) type Offline = Document;

static REGISTRY: LazyLock<Arc<Registry<Offline>>> = LazyLock::new(Default::default);

pub(crate) fn lookup(token: &str) -> Option<Arc<Offline>> {
    REGISTRY.lookup(token).filter(|doc| !doc.needs_open)
}

pub(crate) fn cancel_pending(id: &str, label: &str) {
    REGISTRY.cancel_pending(id, label);
}

pub(crate) fn shutdown() {
    REGISTRY.shutdown();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Lease {
    pub label: String,
    pub instance: String,
}

#[derive(Default)]
struct Lifecycle {
    windows: HashMap<String, String>,
    // Indexed by the stable document ID. Reload and transfer rotate the
    // bearer and the target lease, never the temporary file's ownership.
    temporary: HashMap<String, TempViewer>,
    vault: vault::Suspension,
    activations: focus::Activations,
    transfers: transfer::Transfers,
    mail: mail::Book,
    exit: Option<exit::Batch>,
    locked: bool,
    scripts: bool,
    revision: Option<u64>,
    local_access: Option<(u64, Permissions)>,
}

impl Lifecycle {
    fn verify_instance(&self, lease: &Lease) -> Result<()> {
        if self.locked || self.vault.covered.contains(&lease.label) {
            return Err(stale("preview-locked"));
        }
        if self.windows.get(&lease.label) != Some(&lease.instance) {
            return Err(stale("preview-window"));
        }
        Ok(())
    }

    fn verify(&self, lease: &Lease) -> Result<()> {
        self.verify_instance(lease)?;
        if self.exit.as_ref().is_some_and(exit::Batch::frozen) {
            return Err(stale("preview-exiting"));
        }
        Ok(())
    }
}

pub(crate) struct Owner {
    scope: Scope<Offline>,
    generation: String,
    state: Mutex<Lifecycle>,
}

pub(crate) struct Selection<'a> {
    pub path: &'a str,
    pub source: LocalSource,
    pub read_only_reason: Option<&'a str>,
    pub request_id: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    pub id: String,
    pub generation: u64,
    pub path: String,
    pub name: String,
    pub source: LocalSource,
    pub read_only_reason: Option<String>,
    pub allow_scripts: bool,
    pub allow_network: bool,
    pub allow_resources: bool,
    pub url: String,
    pub token: String,
}

impl From<&Offline> for Preview {
    fn from(doc: &Offline) -> Self {
        Self {
            id: doc.document_id.clone(),
            generation: doc.document_generation,
            path: doc.entry_display.clone(),
            name: doc.entry_name.clone(),
            source: doc.source,
            read_only_reason: doc.read_only_reason.clone(),
            allow_scripts: doc.allow_scripts,
            allow_network: doc.allow_network,
            allow_resources: doc.allow_resources,
            url: doc.url(),
            token: doc.token.clone(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Opened {
    /// A checked local selection has no owner in this profile. Only a
    /// reuse request can produce this answer. A failed check never can.
    Unowned,
    Opened {
        preview: Preview,
    },
    Reused {
        preview: Preview,
    },
    // The requesting window must never receive another instance's bearer.
    Elsewhere {
        document_id: String,
        owner: String,
    },
}

impl Owner {
    pub(crate) fn for_profile(generation: &str) -> Self {
        Self::new(&REGISTRY, generation)
    }

    pub(crate) fn new(registry: &Arc<Registry<Offline>>, generation: &str) -> Self {
        Self {
            scope: registry.scope(),
            generation: generation.to_owned(),
            state: Mutex::default(),
        }
    }

    fn lifecycle(&self) -> MutexGuard<'_, Lifecycle> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Called by the trusted native shell, never by a plugin or preview frame.
    #[cfg(test)]
    pub(crate) fn attach(&self, label: &str) -> Result<Lease> {
        self.attach_native(label).map(|(lease, _)| lease)
    }

    pub(crate) fn attach_native(&self, label: &str) -> Result<(Lease, bool)> {
        validate_owner_window(label)?;
        if label.starts_with("plugin-") {
            return Err(policy("attachment-handoff-only"));
        }
        let mut state = self.lifecycle();
        if state.locked || state.vault.covered.contains(label) {
            return Err(stale("preview-locked"));
        }
        if state.exit.as_ref().is_some_and(exit::Batch::frozen) {
            return Err(stale("preview-exiting"));
        }
        let _active = self.scope.active()?;
        let fresh = !state.windows.contains_key(label);
        let instance = state.windows.entry(label.into()).or_insert_with(new_token);
        let lease = Lease {
            label: label.into(),
            instance: instance.clone(),
        };
        if fresh {
            state.vault.register(&lease);
        }
        Ok((lease, fresh))
    }

    pub(crate) fn detach(&self, lease: &Lease) -> usize {
        let state = self.lifecycle();
        if state.verify_instance(lease).is_err() {
            return 0;
        }
        self.remove_window(state, lease)
    }

    fn remove_window(&self, mut state: MutexGuard<'_, Lifecycle>, lease: &Lease) -> usize {
        if let Some(batch) = state.exit.as_mut() {
            batch.forget_window(lease);
        }
        if lease.label == "main" {
            state.mail.interrupt();
        }
        state.windows.remove(&lease.label);
        state.activations.forget_window(lease);
        state.transfers.forget_window(lease);
        let mut revoked = 0;
        let mut retired = Vec::new();
        if let Ok(mut profile) = self.scope.active() {
            revoked += state.vault.forget_window(&lease.label, &mut profile);
            let owned = profile
                .sessions
                .values()
                .filter(|doc| doc.owner_window == lease.label)
                .cloned()
                .collect::<Vec<_>>();
            for doc in owned {
                revoked += profile.grants.revoke_document(doc.source, &doc.entry_path);
                if let Some(copy) = state.temporary.remove(&doc.document_id) {
                    retired.push(copy);
                }
            }
        }
        revoked += self.scope.close_window(&lease.label);
        drop(state);
        drop(retired);
        revoked
    }

    pub(crate) fn set_locked(&self, locked: bool) {
        let mut state = self.lifecycle();
        state.locked = locked;
        if locked {
            state.exit = None;
            state.mail.interrupt();
            state.windows.clear();
            state.vault = Default::default();
            state.activations = Default::default();
            state.transfers = Default::default();
            self.scope.invalidate_all();
            let retired = std::mem::take(&mut state.temporary);
            drop(state);
            drop(retired);
        }
    }

    pub(crate) fn snapshot(&self, lease: &Lease) -> Result<Vec<Preview>> {
        let state = self.lifecycle();
        state.verify(lease)?;
        let profile = self.scope.active()?;
        let mut views: Vec<Preview> = profile
            .sessions
            .values()
            .filter(|doc| doc.owner_window == lease.label && !doc.needs_open)
            .map(|doc| doc.as_ref().into())
            .collect();
        views.sort_by_key(|doc| doc.generation);
        Ok(views)
    }

    fn current(&self, lease: &Lease, id: &str, generation: u64) -> Result<Arc<Offline>> {
        let doc = self
            .scope
            .active()?
            .sessions
            .current(id, &lease.label)
            .map_err(|_| stale("preview-owner"))?;
        if doc.document_generation != generation {
            return Err(stale("preview-generation"));
        }
        Ok(doc)
    }

    pub(crate) fn reload(&self, lease: &Lease, id: &str, generation: u64) -> Result<Preview> {
        {
            let state = self.lifecycle();
            state.verify(lease)?;
            if self.current(lease, id, generation)?.needs_open {
                return Err(stale("needs-open"));
            }
        }
        let reload = self.scope.prepare_reload(id, &lease.label)?;
        let mut state = self.lifecycle();
        state.verify(lease)?;
        let source = self.current(lease, id, generation)?.source;
        let access = state.permissions_for(source);
        let next = reload.commit(access.scripts, |mut doc| {
            doc.set_permissions(access);
            doc
        })?;
        state.activations.forget_document(id);
        self.scope
            .active()?
            .grants
            .revoke_document(next.source, &next.entry_path);
        Ok(next.as_ref().into())
    }

    pub(crate) fn close(&self, lease: &Lease, id: &str, generation: u64) -> Result<()> {
        self.close_group(
            lease,
            &[Version {
                id: id.to_owned(),
                generation,
            }],
        )
    }

    /// The native coordinator supplies both leases after the recipient is
    /// ready. Only that recipient can read the replacement from its snapshot.
    pub(crate) fn move_document(
        &self,
        owner: &Lease,
        target: &Lease,
        id: &str,
        generation: u64,
    ) -> Result<u64> {
        let mut state = self.lifecycle();
        state.verify(owner)?;
        state.verify(target)?;
        if owner.label == target.label {
            return Err(policy("same-preview-owner"));
        }
        let current = self.current(owner, id, generation)?;
        let mut profile = self.scope.active()?;
        let next_generation = profile.sessions.next_generation();
        let mut doc = current.rotate(next_generation, current.root.clone());
        doc.owner_window = target.label.clone();
        state.activations.forget_document(id);
        profile.grants.revoke_document(doc.source, &doc.entry_path);
        profile.install(id, Arc::new(doc));
        Ok(next_generation)
    }

    /// The legacy migration may advance its own revision. It cannot
    /// override the independent local-file permissions.
    pub(crate) fn apply_offline_revision(&self, revision: u64) -> Result<usize> {
        self.apply_policy(revision, false)
    }

    /// Applies only a committed policy revision. Disabling scripts revokes the
    /// old bearer immediately. Enabling them requires a subsequent user reload.
    fn apply_policy(&self, revision: u64, scripts: bool) -> Result<usize> {
        let mut state = self.lifecycle();
        if state
            .revision
            .is_some_and(|old| old > revision || (old == revision && scripts != state.scripts))
        {
            return Err(stale("preview-policy"));
        }
        let mut profile = self.scope.active()?;
        state.scripts = scripts;
        state.revision = Some(revision);
        if scripts {
            return Ok(0);
        }
        let old: Vec<_> = profile
            .sessions
            .values()
            .filter(|doc| {
                doc.allow_scripts
                    && (state.local_access.is_none() || doc.source != LocalSource::Local)
            })
            .cloned()
            .collect();
        for current in &old {
            state.activations.forget_document(&current.document_id);
            let mut doc = current.rotate(profile.sessions.next_generation(), current.root.clone());
            doc.allow_scripts = false;
            profile.grants.revoke_document(doc.source, &doc.entry_path);
            profile.install(&current.document_id, Arc::new(doc));
        }
        Ok(old.len())
    }
}
