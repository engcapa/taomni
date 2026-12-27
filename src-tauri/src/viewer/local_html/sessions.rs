//! Local HTML session ownership and resource token index.
//!
//! The profile's caller holds its service lock, then the process token-index
//! lock when mutating both. Neither collection acquires locks or owns network
//! transports. The adapter cancels returned sessions at its existing boundary.
use std::{collections::HashMap, sync::Arc};

pub(crate) trait LiveSession {
    fn token(&self) -> &str;
    fn owner_window(&self) -> &str;
    fn profile_generation(&self) -> &str;
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OwnershipError {
    Unknown,
    Owner,
    Generation,
}

pub(crate) struct SessionBook<S> {
    tabs: HashMap<String, Arc<S>>,
    profile_generation: Option<String>,
    next_document_generation: u64,
}

impl<S> Default for SessionBook<S> {
    fn default() -> Self {
        Self {
            tabs: HashMap::new(),
            profile_generation: None,
            next_document_generation: 0,
        }
    }
}

pub(crate) struct TokenIndex<S> {
    by_token: HashMap<String, Arc<S>>,
}

impl<S> Default for TokenIndex<S> {
    fn default() -> Self {
        Self {
            by_token: HashMap::new(),
        }
    }
}

impl<S> TokenIndex<S> {
    pub(crate) fn lookup(&self, token: &str) -> Option<Arc<S>> {
        self.by_token.get(token).cloned()
    }

    /// Process teardown only; detach all token authorities before acquiring
    /// individual service locks (never invert the normal lock order).
    pub(crate) fn take_all(&mut self) -> Vec<Arc<S>> {
        self.by_token.drain().map(|(_, session)| session).collect()
    }
}

impl<S: LiveSession> SessionBook<S> {
    pub(crate) fn profile_generation(&self) -> Option<&str> {
        self.profile_generation.as_deref()
    }

    pub(crate) fn next_generation(&mut self) -> u64 {
        self.next_document_generation = self.next_document_generation.saturating_add(1);
        self.next_document_generation
    }

    pub(crate) fn len(&self) -> usize {
        self.tabs.len()
    }

    pub(crate) fn contains(&self, tab: &str) -> bool {
        self.tabs.contains_key(tab)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &Arc<S>> {
        self.tabs.values()
    }

    pub(crate) fn current(&self, tab: &str, owner: &str) -> Result<Arc<S>, OwnershipError> {
        let session = self.tabs.get(tab).ok_or(OwnershipError::Unknown)?;
        if session.owner_window() != owner {
            return Err(OwnershipError::Owner);
        }
        if self.profile_generation() != Some(session.profile_generation()) {
            return Err(OwnershipError::Generation);
        }
        Ok(session.clone())
    }

    /// The trusted service has already admitted and authorized this session.
    /// Atomically update the tab slot and its token lookup under the caller's
    /// two locks; the returned old session is no longer discoverable.
    pub(crate) fn install(
        &mut self,
        index: &mut TokenIndex<S>,
        tab: &str,
        session: Arc<S>,
    ) -> Option<Arc<S>> {
        let old = self.tabs.insert(tab.to_string(), session.clone());
        if let Some(old) = &old {
            index.by_token.remove(old.token());
        }
        index.by_token.insert(session.token().to_string(), session);
        old
    }

    /// Missing is already closed. An old generation can still be closed by
    /// its current owner; generation equality is required only for use.
    pub(crate) fn close_owned(
        &mut self,
        index: &mut TokenIndex<S>,
        tab: &str,
        owner: &str,
    ) -> Result<Option<Arc<S>>, OwnershipError> {
        let Some(session) = self.tabs.get(tab) else {
            return Ok(None);
        };
        if session.owner_window() != owner {
            return Err(OwnershipError::Owner);
        }
        let removed = self.tabs.remove(tab);
        if let Some(session) = &removed {
            index.by_token.remove(session.token());
        }
        Ok(removed)
    }

    pub(crate) fn remove_where(
        &mut self,
        index: &mut TokenIndex<S>,
        mut matches: impl FnMut(&S) -> bool,
    ) -> Vec<Arc<S>> {
        let ids: Vec<String> = self
            .tabs
            .iter()
            .filter(|(_, session)| matches(session))
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter()
            .filter_map(|id| {
                let session = self.tabs.remove(&id)?;
                index.by_token.remove(session.token());
                Some(session)
            })
            .collect()
    }

    pub(crate) fn drain(&mut self, index: &mut TokenIndex<S>) -> Vec<Arc<S>> {
        self.tabs
            .drain()
            .map(|(_, session)| {
                index.by_token.remove(session.token());
                session
            })
            .collect()
    }

    pub(crate) fn switch_generation(
        &mut self,
        index: &mut TokenIndex<S>,
        generation: &str,
    ) -> Vec<Arc<S>> {
        if self.profile_generation() == Some(generation) {
            return Vec::new();
        }
        let removed = self.drain(index);
        self.profile_generation = Some(generation.to_string());
        removed
    }

    /// Process-wide shutdown only, after its index has already been detached.
    pub(crate) fn take_detached(&mut self) -> Vec<Arc<S>> {
        self.tabs.drain().map(|(_, session)| session).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Session {
        token: &'static str,
        owner: &'static str,
        generation: &'static str,
    }
    impl LiveSession for Session {
        fn token(&self) -> &str {
            self.token
        }
        fn owner_window(&self) -> &str {
            self.owner
        }
        fn profile_generation(&self) -> &str {
            self.generation
        }
    }
    fn live(token: &'static str, owner: &'static str, generation: &'static str) -> Arc<Session> {
        Arc::new(Session {
            token,
            owner,
            generation,
        })
    }

    #[test]
    fn rotation_and_owner_close_preserve_other_profile_and_exact_index() {
        let mut index = TokenIndex::default();
        let mut a = SessionBook::default();
        let mut b = SessionBook::default();
        assert!(a.switch_generation(&mut index, "a").is_empty());
        assert!(b.switch_generation(&mut index, "b").is_empty());
        assert_eq!(a.next_generation(), 1);
        let first = live("one", "main", "a");
        let second = live("two", "main", "b");
        a.install(&mut index, "same-tab", first.clone());
        b.install(&mut index, "same-tab", second.clone());
        assert!(Arc::ptr_eq(&a.current("same-tab", "main").unwrap(), &first));
        assert_eq!(
            a.current("same-tab", "detached").unwrap_err(),
            OwnershipError::Owner
        );
        assert_eq!(
            a.close_owned(&mut index, "same-tab", "detached")
                .unwrap_err(),
            OwnershipError::Owner
        );
        assert!(Arc::ptr_eq(&index.lookup("one").unwrap(), &first));
        assert!(
            a.close_owned(&mut index, "missing", "main")
                .unwrap()
                .is_none()
        );

        let refreshed = live("three", "main", "a");
        let retired = a
            .install(&mut index, "same-tab", refreshed.clone())
            .unwrap();
        assert!(Arc::ptr_eq(&retired, &first));
        assert!(index.lookup("one").is_none());
        assert!(Arc::ptr_eq(&index.lookup("three").unwrap(), &refreshed));
        assert!(Arc::ptr_eq(&index.lookup("two").unwrap(), &second));
        let old = a.switch_generation(&mut index, "a-next");
        assert_eq!(old.len(), 1);
        assert!(Arc::ptr_eq(&old[0], &refreshed));
        assert!(index.lookup("three").is_none());
        assert_eq!(a.next_generation(), 2);
        assert_eq!(
            a.current("same-tab", "main").unwrap_err(),
            OwnershipError::Unknown
        );
        assert!(a.drain(&mut index).is_empty());
        assert!(Arc::ptr_eq(
            &b.current("same-tab", "main").unwrap(),
            &second
        ));
        assert!(Arc::ptr_eq(&index.lookup("two").unwrap(), &second));
        assert!(
            b.close_owned(&mut index, "same-tab", "main")
                .unwrap()
                .is_some()
        );
        assert!(index.lookup("two").is_none());
    }

    #[test]
    fn stale_generation_cannot_be_used_and_revocation_is_selective() {
        let mut index = TokenIndex::default();
        let mut book = SessionBook::default();
        book.switch_generation(&mut index, "current");
        book.install(&mut index, "one", live("token-one", "main", "old"));
        book.install(&mut index, "two", live("token-two", "detached", "current"));
        book.install(&mut index, "three", live("token-three", "main", "current"));
        assert_eq!(
            book.current("one", "main").unwrap_err(),
            OwnershipError::Generation
        );
        // Same-generation observation does not revoke live sessions.
        assert!(book.switch_generation(&mut index, "current").is_empty());
        assert_eq!(book.len(), 3);
        assert!(book.contains("three"));
        assert_eq!(book.values().count(), 3);
        assert_eq!(
            book.remove_where(&mut index, |s| s.owner_window() == "detached")
                .len(),
            1
        );
        assert!(index.lookup("token-two").is_none());
        assert!(index.lookup("token-three").is_some());
        assert!(
            book.close_owned(&mut index, "one", "main")
                .unwrap()
                .is_some()
        );
        assert!(index.lookup("token-one").is_none());
        assert_eq!(book.drain(&mut index).len(), 1);
        assert!(book.drain(&mut index).is_empty());
        assert!(index.take_all().is_empty());
    }
}
