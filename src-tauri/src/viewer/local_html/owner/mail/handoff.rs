//! A registered receiver can resume the exact document it accepted on
//! detach or return. The receiver supplies neither a path nor a new grant.
use super::super::{Preview, Version};
use super::{Lease, MAIL, Owner, PluginRegistry, Result, delivered_attachment, policy, stale};
use crate::viewer::local_html::resource::verify_entry;
use std::sync::Arc;

impl Owner {
    pub(crate) fn reopen_mail(
        &self,
        lease: &Lease,
        version: &Version,
        plugins: &PluginRegistry,
    ) -> Result<Preview> {
        let doc = {
            let state = self.lifecycle();
            state.verify(lease)?;
            let doc = self.current(lease, &version.id, version.generation)?;
            // Only a completed transfer can leave a Mail document pending.
            // Vault suspension retires temporary documents instead.
            if (lease.label != "main" && !lease.label.starts_with("html-preview-"))
                || doc.source != MAIL
                || !doc.needs_open
                || doc.read_only_reason.as_deref() != Some(MAIL.as_str())
                || !state.temporary.contains_key(&doc.document_id)
            {
                return Err(policy("mail-transfer-required"));
            }
            doc
        };
        // A new file at the old path must never be allowed by a prior review,
        // even when its name and extension match the detached reference.
        verify_entry(&doc.base_root, &doc.entry_name, Some(&doc.entry_identity))?;
        if !delivered_attachment(&doc.entry_path, &doc.entry_identity) {
            return Err(policy("attachment-delivery-required"));
        }
        plugins
            .with_mail_html(|_| {
                let mut state = self.lifecycle();
                state.verify(lease)?;
                let current = self.current(lease, &version.id, version.generation)?;
                if !Arc::ptr_eq(&doc, &current) {
                    return Err(stale("preview-generation"));
                }
                let mut profile = self.scope.active()?;
                Ok(Self::activate_checked(&mut state, &mut profile, &doc))
            })
            .ok_or_else(|| policy("mail-registration"))?
    }
}
