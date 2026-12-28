//! Profile-scoped local preview authority. All mutations follow profile ->
//! token index lock order. Shutdown first disables lookups, then takes each
//! profile lock separately. Transport cancellation always runs outside locks.
use super::{
    LocalSource, PreviewAccessError, PreviewAccessKind,
    pending::{GrantRecord, PendingGrants, Validation},
    sessions::{LiveSession, OwnershipError, SessionBook, TokenIndex},
};
use std::{
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::Instant,
};

#[cfg(test)]
mod tests;

pub(crate) trait ManagedSession: LiveSession {
    fn document_generation(&self) -> u64;
    fn source(&self) -> LocalSource;
    fn cancel(&self);
}

pub(crate) struct Registry<S> {
    index: Mutex<Index<S>>,
}

struct Index<S> {
    scopes: Vec<Weak<Mutex<Profile<S>>>>,
    tokens: TokenIndex<S>,
    stopped: bool,
}

impl<S> Default for Registry<S> {
    fn default() -> Self {
        Self {
            index: Mutex::new(Index {
                scopes: Vec::new(),
                tokens: TokenIndex::default(),
                stopped: false,
            }),
        }
    }
}

/// The single owner of one profile. The index has only a weak reference
/// so dropping the service immediately revokes even a retained session.
pub(crate) struct Scope<S: ManagedSession> {
    state: Arc<Mutex<Profile<S>>>,
}

pub(crate) struct Profile<S> {
    registry: Arc<Registry<S>>,
    pub(crate) grants: PendingGrants,
    pub(crate) sessions: SessionBook<S>,
    closed: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn cancel<S: ManagedSession>(sessions: Vec<Arc<S>>) {
    for session in sessions {
        session.cancel();
    }
}

impl<S: ManagedSession> Registry<S> {
    pub(crate) fn scope(self: &Arc<Self>) -> Scope<S> {
        let mut index = lock(&self.index);
        let state = Arc::new(Mutex::new(Profile {
            registry: self.clone(),
            grants: PendingGrants::default(),
            sessions: SessionBook::default(),
            closed: index.stopped,
        }));
        index.scopes.retain(|weak| weak.strong_count() != 0);
        if !index.stopped {
            index.scopes.push(Arc::downgrade(&state));
        }
        Scope { state }
    }

    pub(crate) fn lookup(&self, token: &str) -> Option<Arc<S>> {
        let index = lock(&self.index);
        if index.stopped {
            return None;
        }
        index.tokens.lookup(token)
    }

    /// The active profile may already have changed since issuance. Search
    /// existing scopes only, without starting a service or holding the index
    /// while acquiring profile locks. Never report whether a grant existed.
    pub(crate) fn cancel_pending(&self, id: &str, owner: &str) {
        let scopes = lock(&self.index).scopes.clone();
        for scope in scopes.into_iter().filter_map(|weak| weak.upgrade()) {
            if lock(&scope).grants.cancel_pending(id, owner) {
                return;
            }
        }
    }

    /// Permanently close the process registry before temporary file cleanup.
    /// An open already holding a profile lock may finish its mutation, but
    /// cannot publish a usable capability and will be drained below.
    pub(crate) fn shutdown(&self) {
        let scopes = {
            let mut index = lock(&self.index);
            index.stopped = true;
            std::mem::take(&mut index.scopes)
        };
        for state in scopes.into_iter().filter_map(|weak| weak.upgrade()) {
            let removed = lock(&state).drain(true);
            cancel(removed);
        }
    }
}

impl<S: ManagedSession> Profile<S> {
    fn drain(&mut self, close: bool) -> Vec<Arc<S>> {
        self.closed |= close;
        self.grants.clear();
        self.sessions.drain(&mut lock(&self.registry.index).tokens)
    }

    pub(crate) fn install(&mut self, document: &str, session: Arc<S>) -> Option<Arc<S>> {
        self.sessions
            .install(&mut lock(&self.registry.index).tokens, document, session)
    }

    /// The caller handles cancellation after releasing the profile lock.
    pub(super) fn remove_matching(&mut self, matches: impl FnMut(&S) -> bool) -> Vec<Arc<S>> {
        self.sessions
            .remove_where(&mut lock(&self.registry.index).tokens, matches)
    }
}

impl<S: ManagedSession> Scope<S> {
    pub(crate) fn active(&self) -> Result<MutexGuard<'_, Profile<S>>, PreviewAccessError> {
        let profile = lock(&self.state);
        if profile.closed {
            return Err(PreviewAccessError::new(
                PreviewAccessKind::StaleOwner,
                "preview-closed",
            ));
        }
        Ok(profile)
    }

    pub(super) fn issue(
        &self,
        mut record: GrantRecord,
        validation: Arc<Validation>,
    ) -> Result<(), PreviewAccessError> {
        let mut profile = self.active()?;
        record.issued_generation = profile
            .grants
            .finish_validation(validation, &record.canonical_path)?;
        let generation = record.profile_generation.as_str();
        let mut removed = Vec::new();
        if profile.sessions.profile_generation() != Some(generation) {
            profile.grants.switch_generation(generation);
            let registry = profile.registry.clone();
            let mut index = lock(&registry.index);
            removed = profile
                .sessions
                .switch_generation(&mut index.tokens, generation);
        }
        let result = profile.grants.insert(record, Instant::now());
        drop(profile);
        cancel(removed);
        result
    }

    pub(crate) fn close_document(&self, document: &str, owner: &str) -> Result<(), OwnershipError> {
        let removed = {
            let mut profile = lock(&self.state);
            let registry = profile.registry.clone();
            let mut index = lock(&registry.index);
            profile
                .sessions
                .close_owned(&mut index.tokens, document, owner)?
        };
        if let Some(session) = removed {
            session.cancel();
        }
        Ok(())
    }

    pub(crate) fn revoke_source(&self, source: LocalSource) {
        let removed = {
            let mut profile = lock(&self.state);
            profile.grants.revoke_source(source);
            let registry = profile.registry.clone();
            let mut index = lock(&registry.index);
            profile
                .sessions
                .remove_where(&mut index.tokens, |s| s.source() == source)
        };
        cancel(removed);
    }

    pub(crate) fn close_window(&self, owner: &str) -> usize {
        let (grants, sessions) = {
            let mut profile = lock(&self.state);
            let grants = profile.grants.revoke_owner(owner);
            let registry = profile.registry.clone();
            let mut index = lock(&registry.index);
            let sessions = profile
                .sessions
                .remove_where(&mut index.tokens, |s| s.owner_window() == owner);
            (grants, sessions)
        };
        let released = grants + sessions.len();
        cancel(sessions);
        released
    }

    pub(crate) fn invalidate_all(&self) -> usize {
        let (grants, sessions) = {
            let mut profile = lock(&self.state);
            (profile.grants.len(), profile.drain(false))
        };
        let released = grants + sessions.len();
        cancel(sessions);
        released
    }
}

impl<S: ManagedSession> Drop for Scope<S> {
    fn drop(&mut self) {
        let removed = lock(&self.state).drain(true);
        cancel(removed);
    }
}
