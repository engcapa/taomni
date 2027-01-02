//! Scope live permissions to the original native selection. Imported browser
//! preferences and renderer-supplied URLs never grant these rights.
use super::{Lifecycle, LocalSource, Owner, Result, stale};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Permissions {
    pub scripts: bool,
    pub network: bool,
    pub resources: bool,
}

impl Permissions {
    pub const LOCAL: Self = Self {
        scripts: true,
        network: true,
        resources: true,
    };
    pub const OFFLINE: Self = Self {
        scripts: false,
        network: false,
        resources: true,
    };
    pub const SINGLE: Self = Self {
        resources: false,
        ..Self::OFFLINE
    };

    fn intersect(self, other: Self) -> Self {
        Self {
            scripts: self.scripts && other.scripts,
            network: self.network && other.network,
            resources: self.resources && other.resources,
        }
    }
}

impl Lifecycle {
    pub(super) fn permissions_for(&self, source: LocalSource) -> Permissions {
        match source {
            LocalSource::MailAttachment | LocalSource::RemoteTemp => Permissions::SINGLE,
            LocalSource::Local if self.local_access.is_some() => self.local_access.unwrap().1,
            // The local-file switches must never broaden a project grant.
            LocalSource::Workspace | LocalSource::Local => Permissions {
                scripts: self.scripts,
                ..Permissions::OFFLINE
            },
        }
    }
}

impl Owner {
    pub(crate) fn local_access(&self) -> Option<(u64, Permissions)> {
        self.lifecycle().local_access
    }

    /// Revocations replace the capability, nonce and declared dependency set
    /// under the owner lock. A grant never runs code in an already open file.
    /// Explicit reload/open is required to acquire additional rights.
    pub(crate) fn apply_local_access(&self, revision: u64, access: Permissions) -> Result<usize> {
        let mut state = self.lifecycle();
        if let Some((old, previous)) = state.local_access {
            if old > revision || (old == revision && previous != access) {
                return Err(stale("preview-policy"));
            }
            if old == revision {
                return Ok(0);
            }
        }
        let mut profile = self.scope.active()?;
        state.local_access = Some((revision, access));
        let affected: Vec<_> = profile
            .sessions
            .values()
            .filter(|doc| doc.source == LocalSource::Local && !doc.needs_open)
            .filter_map(|doc| {
                let current = doc.permissions();
                let narrowed = current.intersect(access);
                (current != narrowed).then(|| (doc.clone(), narrowed))
            })
            .collect();
        for (current, narrowed) in &affected {
            state.activations.forget_document(&current.document_id);
            let mut next = current.rotate(profile.sessions.next_generation(), current.root.clone());
            next.set_permissions(*narrowed);
            profile
                .grants
                .revoke_document(next.source, &next.entry_path);
            profile.install(&current.document_id, Arc::new(next));
        }
        Ok(affected.len())
    }
}
