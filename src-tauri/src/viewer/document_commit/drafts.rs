use super::*;
use crate::vault::Vault;
use crate::viewer::document_draft_store::{Checkpoint, DraftEntry, DraftStore, DraftVersion};

pub(crate) struct DraftWrite {
    pub lease: Uuid,
    pub revision: u64,
    pub operations: u32,
    pub bytes: Vec<u8>,
    pub unencrypted_pdf: bool,
}

impl DocumentEdits {
    pub(crate) fn persist_draft(
        &self,
        registry: &PluginRegistry,
        vault: &Vault,
        window: &str,
        write: DraftWrite,
    ) -> Result<DraftVersion, String> {
        self.with_session(registry, window, write.lease, |session, edit| {
            let draft_id = edit
                .draft_id
                .ok_or("revoked: Draft storage is unavailable")?;
            if write.revision <= edit.last_revision {
                return Err("conflict: The revision was already saved".into());
            }
            session.kind.verify(&write.bytes)?;
            session.draft_store()?.persist(
                Checkpoint {
                    draft_id,
                    base_digest: &edit.baseline.digest,
                    base_modified_at: edit.baseline.modified_at,
                    revision: write.revision,
                    operations: write.operations,
                    candidate: &write.bytes,
                },
                (matches!(session.kind, DocumentKind::Pdf)
                    && (!session.original_write || !write.unencrypted_pdf))
                    .then_some(vault),
                || session.active.load(Ordering::Acquire),
            )
        })
    }

    pub(crate) fn list_drafts(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
    ) -> Result<Vec<DraftEntry>, String> {
        self.with_session(registry, window, lease, |session, edit| {
            edit.draft_id
                .ok_or("revoked: Draft storage is unavailable")?;
            session.draft_store()?.list()
        })
    }

    pub(crate) fn read_draft(
        &self,
        registry: &PluginRegistry,
        vault: &Vault,
        window: &str,
        lease: Uuid,
        id: Uuid,
        revision: u64,
        resume: bool,
    ) -> Result<(DraftVersion, Vec<u8>), String> {
        self.with_session(registry, window, lease, |session, edit| {
            edit.draft_id
                .ok_or("revoked: Draft storage is unavailable")?;
            let protection = matches!(session.kind, DocumentKind::Pdf).then_some(vault);
            let (version, bytes) = session
                .draft_store()?
                .read(id, Some(revision), protection)?;
            session.kind.verify(&bytes)?;
            if resume {
                self.ensure_draft_unused(lease, id)?;
                let actual = edit.target.read()?;
                edit.target.matches(&edit.baseline, &actual)?;
                if actual.digest != version.base_digest {
                    return Err("conflict: The draft belongs to an older disk version".into());
                }
                edit.draft_id = Some(id);
            }
            Ok((version, bytes))
        })
    }

    pub(crate) fn discard_draft(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
        id: Uuid,
        revision: u64,
    ) -> Result<bool, String> {
        self.with_session(registry, window, lease, |session, edit| {
            edit.draft_id
                .ok_or("revoked: Draft storage is unavailable")?;
            self.ensure_draft_unused(lease, id)?;
            session.draft_store()?.remove(id, revision)
        })
    }

    fn ensure_draft_unused(&self, current: Uuid, draft_id: Uuid) -> Result<(), String> {
        let entries = self
            .0
            .lock()
            .map_err(|_| "io: Cannot inspect document sessions")?;
        for (_, session) in entries.iter().filter(|(lease, _)| **lease != current) {
            let edit = session
                .edit
                .try_lock()
                .map_err(|_| "busy: Another document transaction is in progress")?;
            if edit.draft_id == Some(draft_id) {
                return Err("busy: Another window already owns this draft".into());
            }
        }
        Ok(())
    }
}

impl Session {
    fn draft_store(&self) -> Result<DraftStore, String> {
        DraftStore::open(&self.profile, &self.slug, self.schema, &self.path)
    }

    pub(super) fn clear_saved_draft(&self, edit: &Edit, revision: u64) {
        let Some(id) = edit.draft_id else {
            return;
        };
        let result = self.draft_store().and_then(|store| {
            if let Some(version) = store
                .list()?
                .into_iter()
                .filter_map(|entry| entry.version)
                .find(|version| version.draft_id == id && version.revision <= revision)
            {
                store.remove(id, version.revision)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            tracing::warn!(module = %self.slug, %error, "Could not remove a saved document draft");
        }
    }
}
