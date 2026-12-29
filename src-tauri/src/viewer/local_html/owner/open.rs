//! Resolve a single-use local selection and publish it under the window lease.
//! File checks run before taking the locks that protect document ownership.
use super::{
    Lease, LocalSource, Opened, Owner, Result, Selection, VerifiedGrant, new_token, policy, stale,
};
use crate::viewer::{
    local_html::{
        access::GrantRequest,
        live::MAX_LOCAL_PREVIEWS,
        pending::{GRANT_TTL_MS, LocalGrantSummary},
        source_changed, too_large,
    },
    temporary::retain_temp_viewer,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) enum OpenIntent {
    Open,
    Reuse,
}

impl Owner {
    pub(crate) fn grant(
        &self,
        lease: &Lease,
        selection: Selection<'_>,
    ) -> Result<LocalGrantSummary> {
        self.authorize_selection(lease, selection, None)
    }

    pub(super) fn authorize_selection(
        &self,
        lease: &Lease,
        selection: Selection<'_>,
        approved: Option<super::mail::ApprovedFile<'_>>,
    ) -> Result<LocalGrantSummary> {
        self.lifecycle().verify(lease)?;
        let Selection {
            path,
            source,
            read_only_reason,
            request_id,
        } = selection;
        if (source == LocalSource::MailAttachment) != approved.is_some() {
            return Err(policy("attachment-handoff-only"));
        }
        if request_id.is_empty()
            || request_id.len() > 128
            || request_id.chars().any(char::is_control)
        {
            return Err(policy("invalid-request"));
        }
        let receipt = self.scope.authorize(
            GrantRequest {
                path,
                source: source.as_str(),
                read_only_reason: read_only_reason
                    .or_else(|| source.is_temp().then(|| source.as_str())),
                owner_window: &lease.label,
                profile_generation: &self.generation,
                request_id: Some(request_id),
                expected_file: approved.map(|file| file.fingerprint()),
            },
            Duration::from_millis(GRANT_TTL_MS),
        )?;
        let state = self.lifecycle();
        if let Err(error) = state.verify(lease) {
            self.scope
                .active()?
                .grants
                .cancel_pending(&receipt.grant_id, &lease.label);
            return Err(error);
        }
        Ok(receipt)
    }

    pub(crate) fn open(&self, lease: &Lease, id: &str, request_id: &str) -> Result<Opened> {
        self.publish(
            lease,
            self.consume(lease, id, request_id)?,
            OpenIntent::Open,
        )
    }

    /// Explorer can activate an existing document without creating a new
    /// preview. The selection must pass exactly the same checks as an open.
    pub(crate) fn reuse(&self, lease: &Lease, id: &str, request_id: &str) -> Result<Opened> {
        let grant = self.consume(lease, id, request_id)?;
        if grant.0.record.source != LocalSource::Local {
            return Err(policy("local-selection-required"));
        }
        self.publish(lease, grant, OpenIntent::Reuse)
    }

    pub(super) fn consume(
        &self,
        lease: &Lease,
        id: &str,
        request_id: &str,
    ) -> Result<VerifiedGrant<()>> {
        {
            let state = self.lifecycle();
            state.verify(lease)?;
            let grant = self.scope.peek_grant(id, &lease.label)?;
            if grant.request_id.as_deref() != Some(request_id) {
                return Err(stale("grant-request"));
            }
        }
        let grant = self.scope.consume_grant::<()>(id, &lease.label)?;
        grant.revalidate(&lease.label)
    }

    pub(super) fn publish(
        &self,
        lease: &Lease,
        grant: VerifiedGrant<()>,
        intent: OpenIntent,
    ) -> Result<Opened> {
        let record = &grant.0.record;
        let source = record.source;
        // Acquire before taking lifecycle or profile locks. An abandoned
        // selection leaves its original registration with the creator.
        let retained = if record.source.is_temp() {
            Some(retain_temp_viewer(&record.canonical_path).map_err(|_| policy("temp-not-owned"))?)
        } else {
            if crate::viewer::is_owned_temp(&record.canonical_path) {
                return Err(policy("temp-source-required"));
            }
            None
        };
        let mut state = self.lifecycle();
        state.verify(lease)?;
        let mut profile = self.scope.active()?;
        if let Some(reference) = state.vault.matching(record) {
            return state.resume_document(lease, &mut profile, reference, grant);
        }
        let existing = profile
            .sessions
            .values()
            .find(|doc| doc.source == record.source && doc.entry_path == record.canonical_path)
            .cloned();
        if let Some(existing) = existing {
            if existing.needs_open
                && existing.owner_window == lease.label
                && !record.source.is_temp()
            {
                if existing.read_only_reason != record.read_only_reason {
                    return Err(policy("conflicting-read-only-grant"));
                }
                // A saved draft may have replaced the file while the receiver
                // was starting. Only a newly validated selection by that
                // receiver may bind the same reference to the new disk bytes.
                let id = &existing.document_id;
                let doc =
                    Arc::new(profile.open_document(id, grant, None, state.scripts_for(source))?);
                profile.grants.revoke_document(doc.source, &doc.entry_path);
                state.activations.forget_document(id);
                profile.install(id, doc.clone());
                return Ok(Opened::Reused {
                    preview: doc.as_ref().into(),
                });
            }
            let record = profile.grants.finish_open(grant.0.record, Instant::now())?;
            if existing.entry_identity != record.identity {
                return Err(source_changed());
            }
            if existing.read_only_reason != record.read_only_reason {
                return Err(policy("conflicting-read-only-grant"));
            }
            return Ok(if existing.owner_window == lease.label {
                Opened::Reused {
                    preview: Self::activate_checked(&mut state, &mut profile, &existing),
                }
            } else {
                state.offer_focus(lease, &existing, record)?;
                Opened::Elsewhere {
                    document_id: existing.document_id.clone(),
                    owner: existing.owner_window.clone(),
                }
            });
        }
        if matches!(intent, OpenIntent::Reuse) {
            // Consume the selection under the same lifecycle and profile
            // locks that guard publication. Expiry or revocation wins even
            // when the file happens to have no document.
            profile.grants.finish_open(grant.0.record, Instant::now())?;
            return Ok(Opened::Unowned);
        }
        if profile.sessions.len() + state.vault.documents.len() >= MAX_LOCAL_PREVIEWS {
            return Err(too_large("too-many-previews"));
        }
        let id = new_token();
        let doc = Arc::new(profile.open_document(&id, grant, None, state.scripts_for(source))?);
        profile.install(&id, doc.clone());
        if let Some(mut copy) = retained {
            copy.adopt();
            state.temporary.insert(id, copy);
        }
        Ok(Opened::Opened {
            preview: doc.as_ref().into(),
        })
    }
}
