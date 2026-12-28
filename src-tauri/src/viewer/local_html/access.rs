//! Issuance, consumption and pinning are independent of tabs, network
//! settings and browser IPC. A consumed handle is still revocable until the
//! caller commits it to a document under the issuing profile lock.
use super::{
    FileIdentity, LocalSource, PreviewAccessError, PreviewAccessKind,
    pending::{GRANT_TTL_MS, GrantRecord, LocalGrantSummary},
    policy,
    resource::{self, PreviewResourceRoot},
    service::{ManagedSession, Profile, Scope},
    validate_entry,
};
use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_ID_LEN: usize = 128;
const MAX_REASON_LEN: usize = 256;

pub(crate) struct GrantRequest<'a> {
    pub path: &'a str,
    pub source: &'a str,
    pub read_only_reason: Option<&'a str>,
    pub owner_window: &'a str,
    pub profile_generation: &'a str,
    pub request_id: Option<&'a str>,
    pub expected_file: Option<&'a str>,
}

pub(crate) fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub(super) fn stale(detail: &'static str) -> PreviewAccessError {
    PreviewAccessError::new(PreviewAccessKind::StaleOwner, detail)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_LEN && !id.chars().any(char::is_control)
}

pub(crate) fn validate_owner_window(owner: &str) -> Result<(), PreviewAccessError> {
    if !valid_id(owner) {
        return Err(policy("invalid-owner"));
    }
    Ok(())
}

impl<S: ManagedSession> Scope<S> {
    pub(crate) fn authorize(
        &self,
        request: GrantRequest<'_>,
        ttl: Duration,
    ) -> Result<LocalGrantSummary, PreviewAccessError> {
        self.authorize_with(request, ttl, validate_entry)
    }

    fn authorize_with(
        &self,
        request: GrantRequest<'_>,
        ttl: Duration,
        validate: impl FnOnce(&str, LocalSource) -> Result<super::ValidatedEntry, PreviewAccessError>,
    ) -> Result<LocalGrantSummary, PreviewAccessError> {
        let GrantRequest {
            path,
            source,
            read_only_reason,
            owner_window,
            profile_generation,
            request_id,
            expected_file,
        } = request;
        validate_owner_window(owner_window)?;
        if !valid_id(profile_generation) {
            return Err(policy("invalid-generation"));
        }
        let source = LocalSource::parse(source)?;
        if read_only_reason.is_some_and(|value| {
            value.is_empty() || value.len() > MAX_REASON_LEN || value.chars().any(char::is_control)
        }) {
            return Err(policy("invalid-read-only-reason"));
        }
        let mut read_only_reason = read_only_reason.map(str::to_owned);
        let request_id = request_id
            .filter(|value| valid_id(value))
            .map(str::to_owned);
        if owner_window.starts_with("plugin-") {
            if source != LocalSource::MailAttachment || request_id.is_none() {
                return Err(policy("attachment-handoff-only"));
            }
            read_only_reason.get_or_insert_with(|| "mail-attachment".into());
        }
        // Reserve before walking the filesystem. Closing an owner, locking
        // the profile or revoking this source must also stop unpublished work.
        let validation = {
            let mut profile = self.active()?;
            let current = profile.sessions.last_generation();
            profile
                .grants
                .begin_validation(owner_window, source, profile_generation, current)?
        };
        let entry = validate(path, source)?;
        if expected_file.is_some_and(|expected| entry.module_fingerprint() != expected) {
            return Err(stale("module-file-changed"));
        }
        let ttl = ttl.min(Duration::from_millis(GRANT_TTL_MS));
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        let record = GrantRecord {
            grant_id: new_token(),
            display_path: entry.display_path,
            canonical_path: entry.canonical_path,
            name: entry.name,
            source,
            read_only_reason,
            owner_window: owner_window.to_string(),
            request_id,
            profile_generation: profile_generation.to_string(),
            issued_generation: 0,
            identity: entry.identity,
            root: entry.root,
            expires_at: now_ms.saturating_add(ttl.as_millis() as u64),
            expires_at_instant: Instant::now() + ttl,
        };
        let summary = record.summary();
        self.issue(record, validation)?;
        Ok(summary)
    }

    pub(crate) fn peek_grant(
        &self,
        id: &str,
        owner: &str,
    ) -> Result<LocalGrantSummary, PreviewAccessError> {
        validate_owner_window(owner)?;
        let profile = self.active()?;
        profile.grants.peek(
            id,
            owner,
            profile.sessions.profile_generation(),
            Instant::now(),
        )
    }

    pub(crate) fn consume_grant<P>(
        &self,
        id: &str,
        owner: &str,
    ) -> Result<ConsumedGrant<P>, PreviewAccessError> {
        validate_owner_window(owner)?;
        let record = {
            let mut profile = self.active()?;
            let Profile {
                grants, sessions, ..
            } = &mut *profile;
            grants.consume(id, owner, sessions.profile_generation(), Instant::now())?
        };
        let root = resource::build_root(&record)?;
        resource::verify_entry(&root, &record.name, Some(&record.identity))?;
        Ok(ConsumedGrant {
            record,
            root: Arc::new(root),
        })
    }
}

#[derive(Debug)]
pub struct ConsumedGrant<P> {
    pub(super) record: Arc<GrantRecord>,
    pub(super) root: Arc<PreviewResourceRoot<P>>,
}

impl<P> ConsumedGrant<P> {
    pub(crate) fn revalidate(self, owner: &str) -> Result<VerifiedGrant<P>, PreviewAccessError> {
        if self.record.owner_window != owner {
            return Err(stale("grant-owner"));
        }
        resource::verify_entry(&self.root, &self.record.name, Some(&self.record.identity))?;
        Ok(VerifiedGrant(self))
    }
}

pub(crate) struct VerifiedGrant<P>(pub(super) ConsumedGrant<P>);

impl<P> VerifiedGrant<P> {
    pub(crate) fn project_entry(&self) -> Option<(&std::path::Path, &FileIdentity)> {
        let record = &self.0.record;
        (!record.source.is_temp()).then_some((&record.canonical_path, &record.identity))
    }
}

#[allow(dead_code)] // opaque capability accessors for Core/tests
impl<P> ConsumedGrant<P> {
    pub fn summary(&self) -> LocalGrantSummary {
        self.record.summary()
    }

    pub fn path(&self) -> &str {
        &self.record.display_path
    }

    pub fn name(&self) -> &str {
        &self.record.name
    }

    pub fn source(&self) -> &'static str {
        self.record.source.as_str()
    }

    pub fn read_only_reason(&self) -> Option<&str> {
        self.record.read_only_reason.as_deref()
    }

    pub fn owner_window(&self) -> &str {
        &self.record.owner_window
    }

    pub fn profile_generation(&self) -> &str {
        &self.record.profile_generation
    }

    pub fn identity_key(&self) -> String {
        self.record.identity_key()
    }
}

#[cfg(test)]
mod tests;
