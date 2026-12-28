//! A live, offline Core document. A fresh token and nonce bind every rendered
//! generation to one verified file, one root and one set of declared assets.
use super::{
    FileIdentity, LocalSource, PreviewAccessError,
    access::{VerifiedGrant, new_token},
    associated::Associated,
    capability::origin,
    context::PreviewContext,
    policy,
    protocol::ResourceSession,
    resource::{self, PreparedResource, PreviewResourceRoot},
    service::{ManagedSession, Profile, Scope},
    sessions::{LiveSession, OwnershipError},
};
use std::{path::PathBuf, sync::Arc, time::Instant};

#[cfg(test)]
mod tests;

pub const MAX_LOCAL_PREVIEWS: usize = 256;

pub(crate) struct Document<P> {
    pub token: String,
    pub document_id: String,
    pub owner_window: String,
    pub profile_generation: String,
    pub document_generation: u64,
    pub entry_path: PathBuf,
    pub entry_name: String,
    associated: Arc<Associated>,
    pub entry_display: String,
    pub entry_identity: FileIdentity,
    pub root: Arc<PreviewResourceRoot<P>>,
    pub base_root: Arc<PreviewResourceRoot<P>>,
    pub source: LocalSource,
    pub read_only_reason: Option<String>,
    pub allow_scripts: bool,
    /// A moved Core document is a reference until the user opens it again.
    /// No active capability or frame may be obtained while this bit is set.
    pub needs_open: bool,
    nonce: String,
}

impl<S: ManagedSession> Profile<S> {
    /// Caller holds the profile lock through publication. The optional reviewed
    /// project root is never available to a temporary or Mail document.
    pub(crate) fn open_document<P>(
        &mut self,
        id: &str,
        VerifiedGrant(grant): VerifiedGrant<P>,
        project: Option<PreviewResourceRoot<P>>,
        scripts: bool,
    ) -> Result<Document<P>, PreviewAccessError> {
        if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return Err(policy("invalid-tab"));
        }
        if self.sessions.profile_generation() != Some(grant.record.profile_generation.as_str()) {
            return Err(super::access::stale("grant-generation"));
        }
        // File authorization alone cannot transfer a live document to a
        // different window or roll back a later reload/permission change.
        // Compare only this slot so unrelated previews may open concurrently.
        if self.sessions.contains(id) {
            let current = self
                .sessions
                .current(id, &grant.record.owner_window)
                .map_err(|_| super::access::stale("tab-owner"))?;
            if current.document_generation() > grant.record.issued_generation {
                return Err(super::access::stale("tab-generation"));
            }
        } else if self.sessions.len() >= MAX_LOCAL_PREVIEWS {
            return Err(super::too_large("too-many-previews"));
        }
        if project.is_some() && grant.record.source.is_temp() {
            return Err(policy("project-document"));
        }
        let record = self.grants.finish_open(grant.record, Instant::now())?;
        Ok(Document {
            token: new_token(),
            nonce: new_token(),
            document_id: id.to_owned(),
            owner_window: record.owner_window,
            profile_generation: record.profile_generation,
            document_generation: self.sessions.next_generation(),
            entry_path: record.canonical_path,
            entry_name: record.name,
            entry_display: record.display_path,
            entry_identity: record.identity,
            base_root: grant.root.clone(),
            root: project.map(Arc::new).unwrap_or(grant.root),
            associated: Default::default(),
            source: record.source,
            read_only_reason: record.read_only_reason,
            allow_scripts: scripts,
            needs_open: false,
        })
    }
}

impl<P> Document<P> {
    pub(crate) fn relative_entry(&self) -> &str {
        match self.root.as_ref() {
            PreviewResourceRoot::Project { entry, .. } => entry,
            _ => &self.entry_name,
        }
    }

    pub(crate) fn url(&self) -> String {
        let entry = self
            .relative_entry()
            .split('/')
            .map(|s| urlencoding::encode(s))
            .collect::<Vec<_>>()
            .join("/");
        format!("{}/{}/{}", origin(), self.token, entry)
    }

    pub(crate) fn context(&self, legacy_network: bool) -> PreviewContext {
        PreviewContext::new(&self.token, &self.nonce, legacy_network, self.allow_scripts)
    }

    pub(crate) fn read_local(
        &self,
        relative: &str,
        legacy_network: bool,
    ) -> Result<PreparedResource, String> {
        resource::read_resource(
            self.root.as_ref(),
            self.relative_entry(),
            &self.entry_identity,
            &self.associated,
            self.context(legacy_network),
            relative,
        )
    }

    pub(crate) fn rotate(&self, generation: u64, root: Arc<PreviewResourceRoot<P>>) -> Self {
        Self {
            token: new_token(),
            nonce: new_token(),
            document_id: self.document_id.clone(),
            owner_window: self.owner_window.clone(),
            profile_generation: self.profile_generation.clone(),
            document_generation: generation,
            entry_path: self.entry_path.clone(),
            entry_name: self.entry_name.clone(),
            entry_display: self.entry_display.clone(),
            entry_identity: self.entry_identity.clone(),
            base_root: self.base_root.clone(),
            root,
            associated: Default::default(),
            source: self.source,
            read_only_reason: self.read_only_reason.clone(),
            allow_scripts: self.allow_scripts,
            needs_open: self.needs_open,
        }
    }
}

pub(crate) trait PreviewSession: ManagedSession {
    type Project;
    fn document(&self) -> &Document<Self::Project>;
}

impl<P> PreviewSession for Document<P> {
    type Project = P;
    fn document(&self) -> &Self {
        self
    }
}

/// Reload holds the original session alive, never the profile lock. Closing,
/// moving or replacing the document revokes the right to publish this result.
pub(crate) struct Reload<'a, S: PreviewSession> {
    scope: &'a Scope<S>,
    original: Arc<S>,
    identity: FileIdentity,
}

fn stale_owner(error: OwnershipError) -> PreviewAccessError {
    super::access::stale(match error {
        OwnershipError::Unknown => "tab-unknown",
        OwnershipError::Owner => "tab-owner",
        OwnershipError::Generation => "tab-generation",
    })
}

impl<S: PreviewSession> Scope<S> {
    pub(crate) fn prepare_reload(
        &self,
        id: &str,
        owner: &str,
    ) -> Result<Reload<'_, S>, PreviewAccessError> {
        let original = self
            .active()?
            .sessions
            .current(id, owner)
            .map_err(stale_owner)?;
        let document = original.document();
        let identity = resource::verify_entry(&document.root, &document.entry_name, None)?;
        Ok(Reload {
            scope: self,
            original,
            identity,
        })
    }
}

impl<S: PreviewSession> Reload<'_, S> {
    /// The adapter supplies only an in-memory wrapper. All disk checks and
    /// transport preparation must finish before this atomic replacement.
    pub(crate) fn commit(
        self,
        scripts: bool,
        wrap: impl FnOnce(Document<S::Project>) -> S,
    ) -> Result<Arc<S>, PreviewAccessError> {
        let document = self.original.document();
        let id = &document.document_id;
        let mut profile = self.scope.active()?;
        let current = profile
            .sessions
            .current(id, &document.owner_window)
            .map_err(stale_owner)?;
        if !Arc::ptr_eq(&current, &self.original) {
            return Err(stale_owner(OwnershipError::Generation));
        }
        let mut next = document.rotate(profile.sessions.next_generation(), document.root.clone());
        next.entry_identity = self.identity;
        next.allow_scripts = scripts;
        let session = Arc::new(wrap(next));
        let replaced = profile.install(id, session.clone());
        drop(profile);
        if let Some(old) = replaced {
            old.cancel();
        }
        Ok(session)
    }
}

impl<P> LiveSession for Document<P> {
    fn token(&self) -> &str {
        &self.token
    }
    fn owner_window(&self) -> &str {
        &self.owner_window
    }
    fn profile_generation(&self) -> &str {
        &self.profile_generation
    }
}

impl<P> ManagedSession for Document<P> {
    fn document_generation(&self) -> u64 {
        self.document_generation
    }

    fn source(&self) -> LocalSource {
        self.source
    }
    fn cancel(&self) {}
}

impl<P: Send + Sync + 'static> ResourceSession for Document<P> {
    fn read(&self, relative: &str) -> Result<PreparedResource, String> {
        if self.needs_open {
            return Err("preview requires an explicit open".into());
        }
        self.read_local(relative, false)
    }
}
