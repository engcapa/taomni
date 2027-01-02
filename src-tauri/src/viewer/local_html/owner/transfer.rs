//! The initiating window never chooses a destination or supplies document
//! metadata. A detached receiver has to arrive before any grant is retired.
use super::{
    Lease, Lifecycle, Offline, Opened, Owner, Preview, Result, Selection, Version, new_token, stale,
};
use crate::viewer::local_html::{
    LocalSource, live::MAX_LOCAL_PREVIEWS, policy, service::Profile, too_large,
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

mod reservations;

const READY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingDocument {
    pub id: String,
    pub generation: u64,
    pub path: String,
    pub name: String,
    pub source: LocalSource,
    pub read_only_reason: Option<String>,
}

impl From<&Offline> for PendingDocument {
    fn from(doc: &Offline) -> Self {
        Self {
            id: doc.document_id.clone(),
            generation: doc.document_generation,
            path: doc.entry_display.clone(),
            name: doc.entry_name.clone(),
            source: doc.source,
            read_only_reason: doc.read_only_reason.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DetachedGroup {
    pub documents: Vec<PendingDocument>,
    pub active_id: String,
}

struct Plan {
    from: Lease,
    recipient: Option<Lease>,
    notice: String,
    versions: Vec<Version>,
    active_id: String,
    expires: Instant,
    ready: oneshot::Sender<()>,
}

#[derive(Default)]
pub(super) struct Transfers(HashMap<String, Plan>);

impl Transfers {
    pub(super) fn forget_documents(&mut self, retired: &HashSet<&str>) {
        self.0.retain(|_, plan| {
            !plan
                .versions
                .iter()
                .any(|v| retired.contains(v.id.as_str()))
        });
    }

    pub(super) fn forget_window(&mut self, lease: &Lease) {
        self.0
            .retain(|target, plan| *target != lease.label && plan.from != *lease);
    }
}

pub(crate) struct PendingMove<'a> {
    owner: &'a Owner,
    pub label: String,
    pub notice: String,
    expires: Instant,
    ready: oneshot::Receiver<()>,
}

impl Drop for PendingMove<'_> {
    fn drop(&mut self) {
        let mut state = self.owner.lifecycle();
        let plans = &mut state.transfers.0;
        // A return targets the stable main label. A previous sender can
        // finish after the next child has already reserved that label.
        if plans
            .get(&self.label)
            .is_some_and(|plan| plan.notice == self.notice)
        {
            plans.remove(&self.label);
        }
    }
}

impl PendingMove<'_> {
    pub(crate) async fn wait(mut self) -> Result<()> {
        tokio::time::timeout_at(self.expires.into(), &mut self.ready)
            .await
            .map_err(|_| stale("transfer-timeout"))?
            .map_err(|_| stale("transfer-cancelled"))
    }
}

impl Owner {
    /// The shell resolves all dirty-document decisions before it asks for
    /// removal. One changed or foreign version rejects the entire selection.
    pub(crate) fn close_group(&self, lease: &Lease, versions: &[Version]) -> Result<()> {
        let mut state = self.lifecycle();
        state.verify(lease)?;
        if versions.is_empty() || versions.len() > MAX_LOCAL_PREVIEWS {
            return Err(policy("invalid-close"));
        }
        let mut ids = HashSet::new();
        let mut profile = self.scope.active()?;
        let mut selected = Vec::with_capacity(versions.len());
        let mut pending = Vec::new();
        for version in versions {
            if !ids.insert(version.id.as_str()) {
                return Err(policy("duplicate-close"));
            }
            if state.vault.exact(lease, version)?.is_some() {
                pending.push(&version.id);
                continue;
            }
            let doc = profile
                .sessions
                .current(&version.id, &lease.label)
                .map_err(|_| stale("preview-owner"))?;
            if doc.document_generation != version.generation {
                return Err(stale("preview-generation"));
            }
            selected.push(doc);
        }
        for doc in selected {
            state.activations.forget_document(&doc.document_id);
            profile.grants.revoke_document(doc.source, &doc.entry_path);
        }
        for id in &pending {
            let item = state
                .vault
                .documents
                .remove(*id)
                .expect("validated reference");
            profile
                .grants
                .revoke_document(item.document.source, &item.path);
        }
        let removed = profile.remove_matching(|doc| ids.contains(doc.document_id.as_str()));
        debug_assert_eq!(removed.len() + pending.len(), versions.len());
        let retired: Vec<_> = ids
            .iter()
            .filter_map(|id| state.temporary.remove(*id))
            .collect();
        drop(profile);
        drop(state);
        drop(removed); // Offline documents own no network cancellation handles.
        drop(retired);
        Ok(())
    }

    pub(crate) fn permits_detached_window(&self, label: &str) -> bool {
        let state = self.lifecycle();
        !state.locked
            && label.starts_with("html-preview-")
            && (state.windows.contains_key(label)
                || state
                    .transfers
                    .0
                    .get(label)
                    .is_some_and(|plan| plan.expires > Instant::now() && !plan.ready.is_closed()))
    }

    pub(crate) fn receive_detach(&self, to: &Lease) -> Result<DetachedGroup> {
        self.receive_group(to, None)
    }

    pub(crate) fn accept_return(&self, to: &Lease, notice: &str) -> Result<DetachedGroup> {
        self.receive_group(to, Some(notice))
    }

    /// The exact recipient may decline while a dirty-document decision is
    /// open. Dropping the sender wakes the child without touching its files.
    pub(crate) fn decline_return(&self, to: &Lease, notice: &str) -> Result<()> {
        let mut state = self.lifecycle();
        state.verify_instance(to)?;
        let plans = &mut state.transfers.0;
        if to.label != "main"
            || !plans
                .get(&to.label)
                .is_some_and(|plan| plan.recipient.as_ref() == Some(to) && plan.notice == notice)
        {
            return Err(stale("transfer-unknown"));
        }
        plans.remove(&to.label);
        Ok(())
    }

    /// Validate the entire set before retiring a single bearer. The lifecycle
    /// lock keeps both leases and every version stable through publication.
    fn receive_group(&self, to: &Lease, notice: Option<&str>) -> Result<DetachedGroup> {
        let mut state = self.lifecycle();
        state.verify(to)?;
        let plans = &mut state.transfers.0;
        let matches = plans
            .get(&to.label)
            .is_some_and(|plan| match (&plan.recipient, notice) {
                (None, None) => to.label.starts_with("html-preview-"),
                (Some(lease), Some(id)) => lease == to && plan.notice == id,
                _ => false,
            });
        if !matches {
            return Err(stale("transfer-unknown"));
        }
        let plan = plans
            .remove(&to.label)
            .expect("checked under lifecycle lock");
        state.verify(&plan.from)?;
        let mut profile = self.scope.active()?;
        let entries = reservations::selection(
            &state,
            &profile,
            &plan.from,
            &plan.versions,
            notice.is_some(),
        )?;
        if plan.expires <= Instant::now() || plan.ready.send(()).is_err() {
            return Err(stale("transfer-cancelled"));
        }
        let mut documents = Vec::with_capacity(entries.len());
        for item in entries {
            let generation = profile.sessions.next_generation();
            match item {
                reservations::Entry::Suspended(id) => {
                    state.activations.forget_document(&id);
                    let reference = state
                        .vault
                        .documents
                        .get_mut(&id)
                        .expect("validated suspended reference");
                    profile
                        .grants
                        .revoke_document(reference.document.source, &reference.path);
                    reference.owner.clone_from(&to.label);
                    reference.document.generation = generation;
                    documents.push(reference.document.clone());
                }
                reservations::Entry::Live(original) => {
                    let id = &original.document_id;
                    let mut moved = original.rotate(generation, original.base_root.clone());
                    moved.owner_window.clone_from(&to.label);
                    moved.set_permissions(super::Permissions::SINGLE);
                    moved.needs_open = true;
                    state.activations.forget_document(id);
                    profile
                        .grants
                        .revoke_document(moved.source, &moved.entry_path);
                    documents.push(PendingDocument::from(&moved));
                    profile.install(id, Arc::new(moved));
                }
            }
        }
        Ok(DetachedGroup {
            documents,
            active_id: plan.active_id,
        })
    }

    pub(crate) fn pending(&self, lease: &Lease) -> Result<Vec<PendingDocument>> {
        let state = self.lifecycle();
        state.verify(lease)?;
        let profile = self.scope.active()?;
        let mut entries = profile
            .sessions
            .values()
            .filter(|doc| doc.owner_window == lease.label && doc.needs_open)
            .map(|doc| PendingDocument::from(doc.as_ref()))
            .collect::<Vec<_>>();
        entries.extend(
            state
                .vault
                .documents
                .values()
                .filter(|item| item.owner == lease.label)
                .map(|item| item.document.clone()),
        );
        entries.sort_by_key(|doc| doc.generation);
        Ok(entries)
    }

    /// Only the registered file may be re-granted, never a caller-selected
    /// path. The signed Mail handoff has its own admission requirements.
    pub(crate) fn reopen_pending(
        &self,
        lease: &Lease,
        version: &Version,
        request_id: &str,
    ) -> Result<Preview> {
        let current = {
            let state = self.lifecycle();
            state.verify(lease)?;
            if let Some(item) = state.vault.exact(lease, version)? {
                item.document.clone()
            } else {
                let doc = self.current(lease, &version.id, version.generation)?;
                if !doc.needs_open {
                    return Err(policy("explicit-handoff-required"));
                }
                PendingDocument::from(doc.as_ref())
            }
        };
        if current.source == LocalSource::MailAttachment {
            return Err(policy("explicit-handoff-required"));
        }
        let grant = self.grant(
            lease,
            Selection {
                path: &current.path,
                source: current.source,
                read_only_reason: current.read_only_reason.as_deref(),
                request_id,
            },
        )?;
        {
            let state = self.lifecycle();
            let check = state.verify(lease).and_then(|()| {
                if state.vault.exact(lease, version)?.is_none() {
                    let doc = self.current(lease, &version.id, version.generation)?;
                    if !doc.needs_open {
                        return Err(stale("preview-generation"));
                    }
                }
                if grant.path != current.path || grant.name != current.name {
                    return Err(stale("preview-owner"));
                }
                Ok(())
            });
            if let Err(error) = check {
                self.scope
                    .active()?
                    .grants
                    .cancel_pending(&grant.grant_id, &lease.label);
                return Err(error);
            }
        }
        match self.open(lease, &grant.grant_id, request_id)? {
            Opened::Reused { preview } if preview.id == version.id => Ok(preview),
            _ => Err(stale("preview-owner")),
        }
    }

    /// Re-enable a suspended document only after the user re-selected that
    /// exact file and the renewed identity and read-only reason matched.
    pub(super) fn activate_checked(
        state: &mut Lifecycle,
        profile: &mut Profile<Offline>,
        doc: &Offline,
    ) -> Preview {
        if !doc.needs_open {
            return doc.into();
        }
        let mut next = doc.rotate(profile.sessions.next_generation(), doc.base_root.clone());
        next.set_permissions(state.permissions_for(doc.source));
        next.needs_open = false;
        state.activations.forget_document(&doc.document_id);
        profile
            .grants
            .revoke_document(next.source, &next.entry_path);
        let preview = Preview::from(&next);
        profile.install(&doc.document_id, Arc::new(next));
        preview
    }
}
