//! A Vault lock retires all file handles, grants, tokens and exit decisions.
//! Only the native window registration and plain local document references
//! survive. Neither a renderer event nor an unlock reads the files again.
use super::{
    Lease, Lifecycle, Offline, Opened, Owner, PendingDocument, Preview, Result, VerifiedGrant,
    Version, new_token, policy, stale,
};
use crate::viewer::local_html::{pending::GrantRecord, service::Profile};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

#[derive(Clone)]
pub(super) struct Reference {
    pub owner: String,
    pub path: PathBuf,
    pub document: PendingDocument,
}

#[derive(Default)]
pub(super) struct Suspension {
    // The first lease identifies the native destruction callback across any
    // number of lease rotations. It cannot authorize document operations.
    registered: HashMap<String, String>,
    pub(super) covered: HashSet<String>,
    pub documents: HashMap<String, Reference>,
    epoch: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VaultStatus {
    pub epoch: u64,
    pub locked: bool,
    pub pending: bool,
    pub covered: bool,
    pub review_required: bool,
}

impl Suspension {
    pub(super) fn register(&mut self, lease: &Lease) {
        self.registered
            .insert(lease.label.clone(), lease.instance.clone());
    }

    pub(super) fn forget_window(&mut self, label: &str, profile: &mut Profile<Offline>) -> usize {
        self.registered.remove(label);
        self.covered.remove(label);
        let mut removed = 0;
        self.documents.retain(|_, item| {
            if item.owner != label {
                return true;
            }
            removed += 1 + profile
                .grants
                .revoke_document(item.document.source, &item.path);
            false
        });
        removed
    }

    pub(super) fn matching(&self, record: &GrantRecord) -> Option<Reference> {
        self.documents
            .values()
            .find(|item| {
                item.document.source == record.source && item.path == record.canonical_path
            })
            .cloned()
    }

    pub(super) fn exact(&self, lease: &Lease, version: &Version) -> Result<Option<&Reference>> {
        let Some(reference) = self.documents.get(&version.id) else {
            return Ok(None);
        };
        if reference.owner != lease.label || reference.document.generation != version.generation {
            return Err(stale("preview-generation"));
        }
        Ok(Some(reference))
    }
}

impl Owner {
    /// A Destroyed event is tied to the original native window, even while
    /// locked. It never detaches another window that later reused the label.
    pub(crate) fn destroy_native(&self, original: &Lease) -> usize {
        let state = self.lifecycle();
        if state.vault.registered.get(&original.label) != Some(&original.instance) {
            return 0;
        }
        let Some(instance) = state.windows.get(&original.label).cloned() else {
            return 0;
        };
        self.remove_window(
            state,
            &Lease {
                label: original.label.clone(),
                instance,
            },
        )
    }

    pub(crate) fn suspend_for_vault(&self) -> Vec<String> {
        let mut state = self.lifecycle();
        state.locked = true;
        state.mail.interrupt();
        state.exit = None;
        state.transfers = Default::default();
        state.activations = Default::default();
        state.vault.epoch = state.vault.epoch.saturating_add(1);
        for instance in state.windows.values_mut() {
            *instance = new_token();
        }
        let labels = state.windows.keys().cloned().collect::<Vec<_>>();
        state.vault.covered.extend(
            labels
                .iter()
                .filter(|label| label.starts_with("html-preview-"))
                .cloned(),
        );
        if let Ok(mut profile) = self.scope.active() {
            let mut refs = profile
                .sessions
                .values()
                .filter(|doc| !doc.source.is_temp())
                .map(|doc| Reference {
                    owner: doc.owner_window.clone(),
                    path: doc.entry_path.clone(),
                    document: doc.as_ref().into(),
                })
                .collect::<Vec<_>>();
            refs.sort_by_key(|item| item.document.generation);
            for mut item in refs {
                item.document.generation = profile.sessions.next_generation();
                state.vault.documents.insert(item.document.id.clone(), item);
            }
        }
        self.scope.invalidate_all();
        let retired = std::mem::take(&mut state.temporary);
        drop(state);
        drop(retired);
        labels
    }

    pub(crate) fn resume_after_unlock(&self) -> Vec<String> {
        let mut state = self.lifecycle();
        if !state.locked {
            return Vec::new();
        }
        state.locked = false;
        state.vault.epoch = state.vault.epoch.saturating_add(1);
        state.windows.keys().cloned().collect()
    }

    /// Available to the registered shell even when ordinary IPC is denied.
    /// The response contains neither a lease nor any document metadata.
    pub(crate) fn vault_status(&self, label: &str) -> Result<VaultStatus> {
        let state = self.lifecycle();
        if label != "main" && !state.windows.contains_key(label) {
            return Err(stale("preview-window"));
        }
        Ok(VaultStatus {
            epoch: state.vault.epoch,
            locked: state.locked,
            pending: state
                .vault
                .documents
                .values()
                .any(|item| item.owner == label),
            covered: state.vault.covered.contains(label),
            review_required: label == "main" && !state.vault.documents.is_empty(),
        })
    }

    /// The WebView has unmounted its old content. A stale acknowledgement
    /// cannot re-show a newly hidden window or the main shell.
    pub(crate) fn confirm_cover(&self, label: &str, epoch: u64) -> Result<()> {
        let mut state = self.lifecycle();
        if state.vault.epoch != epoch || !state.vault.covered.remove(label) {
            return Err(stale("preview-window"));
        }
        Ok(())
    }
}

impl Lifecycle {
    pub(super) fn resume_document(
        &mut self,
        lease: &Lease,
        profile: &mut Profile<Offline>,
        reference: Reference,
        grant: VerifiedGrant,
    ) -> Result<Opened> {
        let record = &grant.0.record;
        let pending = &reference.document;
        if record.read_only_reason != pending.read_only_reason {
            return Err(policy("conflicting-read-only-grant"));
        }
        if record.issued_generation < pending.generation || record.source.is_temp() {
            return Err(stale("preview-generation"));
        }
        if !self.windows.contains_key(&reference.owner)
            || self.vault.covered.contains(&reference.owner)
        {
            return Err(stale("preview-window"));
        }
        let elsewhere = lease.label != reference.owner;
        let intent = elsewhere.then(|| record.as_ref().clone());
        let id = &pending.id;
        let mut doc = profile.open_document(id, grant, self.permissions_for(pending.source))?;
        let result = if let Some(intent) = intent {
            // Opening the same file from main must still use the recipient's
            // one-use focus confirmation. Until it succeeds this remains
            // the exact pending version the child can close or reopen.
            doc.owner_window = reference.owner.clone();
            doc.document_generation = pending.generation;
            doc.needs_open = true;
            doc.set_permissions(super::Permissions::SINGLE);
            self.offer_focus(lease, &doc, intent)?;
            Opened::Elsewhere {
                document_id: id.clone(),
                owner: reference.owner,
            }
        } else {
            Opened::Reused {
                preview: Preview::from(&doc),
            }
        };
        profile.grants.revoke_document(doc.source, &doc.entry_path);
        profile.install(id, Arc::new(doc));
        self.vault.documents.remove(id);
        Ok(result)
    }
}
