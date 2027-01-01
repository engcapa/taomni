//! Only the original main window can manage this Core permission. Retiring
//! the permission invalidates a review, a validated but unpublished grant,
//! and every installed representation of the affected temporary files.
use super::super::{Lifecycle, Offline};
use super::{Allow, Lease, MAIL, Owner, Result, Saved, Store, policy, stale};
use crate::viewer::{local_html::service::Profile, temporary::TempViewer};
use serde::Serialize;
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Weak},
    time::Instant,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Permission {
    pub scope: Option<Allow>,
    pub pending: bool,
    pub active: bool,
    pub revision: String,
}

fn inspect(state: &mut Lifecycle, profile: &Profile<Offline>, saved: &Saved) -> Permission {
    let now = Instant::now();
    state.mail.prune(now);
    let active = profile.sessions.values().any(|doc| doc.source == MAIL)
        || profile.grants.has_source(MAIL, now);
    let pending = state.mail.pending.is_some();
    Permission {
        scope: state.mail.scope(saved),
        pending,
        active,
        revision: format!(
            "{}.{}.{}.{}",
            state.mail.revision,
            saved.tag(),
            pending as u8,
            active as u8
        ),
    }
}

fn retire(state: &mut Lifecycle, profile: &mut Profile<Offline>) -> Vec<TempViewer> {
    state.mail.interrupt();
    state.mail.session = None;
    profile.grants.revoke_source(MAIL);
    let removed = profile.remove_matching(|doc| doc.source == MAIL);
    if removed.is_empty() {
        return Vec::new();
    }
    state.exit = None;
    let ids: HashSet<_> = removed.iter().map(|doc| doc.document_id.as_str()).collect();
    state.transfers.forget_documents(&ids);
    ids.into_iter()
        .filter_map(|id| {
            state.activations.forget_document(id);
            state.temporary.remove(id)
        })
        .collect()
}

impl Owner {
    pub(crate) fn mail_permission(&self, data: &Path, lease: &Lease) -> Result<Permission> {
        self.verify_manager(lease)?;
        let disk = Store::acquire(data, &self.generation)?;
        let mut state = self.lifecycle();
        state.verify(lease)?;
        let profile = self.scope.active()?;
        Ok(inspect(&mut state, &profile, disk.saved()))
    }

    fn verify_manager(&self, lease: &Lease) -> Result<()> {
        if lease.label != "main" {
            return Err(policy("mail-permission-main"));
        }
        self.lifecycle().verify(lease)
    }

    pub(crate) fn revoke_mail(&self, data: &Path, lease: &Lease, revision: &str) -> Result<()> {
        self.verify_manager(lease)?;
        let disk = Store::acquire(data, &self.generation)?;
        let remove = disk
            .saved()
            .allowed
            .then(|| disk.stage(false))
            .transpose()?;
        let retired = {
            let mut state = self.lifecycle();
            state.verify(lease)?;
            let mut profile = self.scope.active()?;
            if inspect(&mut state, &profile, disk.saved()).revision != revision {
                return Err(stale("mail-permission-changed"));
            }
            if let Some(staged) = remove {
                staged.publish()?;
            }
            retire(&mut state, &mut profile)
        };
        drop(disk);
        drop(retired);
        Ok(())
    }

    fn stop_mail(&self) {
        let retired = {
            let mut state = self.lifecycle();
            let Ok(mut profile) = self.scope.active() else {
                return;
            };
            retire(&mut state, &mut profile)
        };
        drop(retired);
    }
}

/// Invoked under the registry's lifecycle gate. The inactive module cannot
/// use a durable decision. Session and in-flight rights end immediately.
#[derive(Debug)]
pub(crate) struct MailCleanup(Weak<Owner>);

impl MailCleanup {
    pub(crate) fn new(owner: &Arc<Owner>) -> Self {
        Self(Arc::downgrade(owner))
    }
}

impl crate::plugin::ModuleCleanup for MailCleanup {
    fn prepare_stop(&self, slug: &str) -> std::result::Result<(), String> {
        if slug == "mail"
            && let Some(owner) = self.0.upgrade()
        {
            owner.stop_mail();
        }
        Ok(())
    }
}
