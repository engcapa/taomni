//! One-time Core local preview grants. The caller owns synchronization with
//! the live session table and profile generation, and validates the trusted
//! caller and selected file before issuing a record. This book never opens a
//! network connection, observes a Browser tab, or writes persistent state.
use super::{FileIdentity, GrantRoot, LocalSource, PreviewAccessError, PreviewAccessKind};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::Instant,
};

pub(crate) const GRANT_TTL_MS: u64 = 60_000;
const MAX_PENDING_GRANTS: usize = 512;

#[derive(Debug, Clone)]
pub(crate) struct GrantRecord {
    pub grant_id: String,
    pub display_path: String,
    pub canonical_path: PathBuf,
    pub name: String,
    pub source: LocalSource,
    pub read_only_reason: Option<String>,
    pub owner_window: String,
    pub request_id: Option<String>,
    pub profile_generation: String,
    /// Upper bound for replacing an existing document, captured under the
    /// profile lock before file I/O. Attachment handoff must retain this bound.
    pub issued_generation: u64,
    pub identity: FileIdentity,
    pub root: GrantRoot,
    pub expires_at: u64,
    pub expires_at_instant: Instant,
}

impl GrantRecord {
    pub(crate) fn identity_key(&self) -> String {
        format!("{}#{}", self.display_path, self.identity.key())
    }

    pub(crate) fn summary(&self) -> LocalGrantSummary {
        LocalGrantSummary {
            grant_id: self.grant_id.clone(),
            path: self.display_path.clone(),
            name: self.name.clone(),
            source: self.source.as_str().into(),
            read_only_reason: self.read_only_reason.clone(),
            owner_window: self.owner_window.clone(),
            request_id: self.request_id.clone(),
            expires_at: self.expires_at,
            identity_key: self.identity_key(),
        }
    }
}

/// Public summary returned by `peek_grant` without consuming the grant.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalGrantSummary {
    pub grant_id: String,
    pub path: String,
    pub name: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    pub owner_window: String,
    #[serde(skip)]
    pub(crate) request_id: Option<String>,
    pub expires_at: u64,
    /// Canonical path plus metadata identity; non-secret and stable for one
    /// on-disk version of the document.
    pub identity_key: String,
}

fn stale(detail: &'static str) -> PreviewAccessError {
    PreviewAccessError::new(PreviewAccessKind::StaleOwner, detail)
}

/// Registered before file I/O. The validating caller owns the only strong
/// reference, so failed reads do not need a second lock for cleanup.
pub(super) struct Validation {
    owner: String,
    source: LocalSource,
    generation: String,
    document_generation: u64,
}

/// A validation starts before the filesystem tells us its canonical path.
/// Remember only the files retired while that bounded operation was alive.
/// This avoids both an unbounded list of past paths and a profile-wide reset
/// that would cancel an unrelated selection in another window.
struct Validating {
    ticket: Weak<Validation>,
    retired: Vec<Arc<Path>>,
}

#[derive(Default)]
pub(crate) struct PendingGrants {
    validating: Vec<Validating>,
    records: HashMap<String, GrantRecord>,
    // Once consumed, a grant is never discoverable via peek or consume again.
    // The owning service can still revoke the exact in-flight allocation while
    // the caller verifies the file outside the profile lock.
    opening: HashMap<String, Weak<GrantRecord>>,
}
impl PendingGrants {
    pub(super) fn begin_validation(
        &mut self,
        owner: &str,
        source: LocalSource,
        generation: &str,
        document_generation: u64,
    ) -> Result<Arc<Validation>, PreviewAccessError> {
        self.validating.retain(|v| v.ticket.strong_count() > 0);
        if self.validating.len() >= MAX_PENDING_GRANTS {
            return Err(super::too_large("too-many-grants"));
        }
        let validation = Arc::new(Validation {
            owner: owner.to_owned(),
            source,
            generation: generation.to_owned(),
            document_generation,
        });
        self.validating.push(Validating {
            ticket: Arc::downgrade(&validation),
            retired: Vec::new(),
        });
        Ok(validation)
    }

    pub(super) fn finish_validation(
        &mut self,
        validation: Arc<Validation>,
        path: &Path,
    ) -> Result<u64, PreviewAccessError> {
        let ticket = Arc::downgrade(&validation);
        let index = self
            .validating
            .iter()
            .position(|v| v.ticket.ptr_eq(&ticket))
            .ok_or_else(|| stale("grant-revoked"))?;
        let checked = self.validating.swap_remove(index);
        if checked.retired.iter().any(|p| p.as_ref() == path) {
            return Err(stale("preview-generation"));
        }
        Ok(validation.document_generation)
    }

    pub(super) fn switch_generation(&mut self, generation: &str) {
        // Concurrent first opens of the same profile remain independent.
        self.validating.retain(|item| {
            item.ticket
                .upgrade()
                .is_some_and(|v| v.generation == generation)
        });
        self.records.clear();
        self.opening.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.records.len()
            + self
                .opening
                .values()
                .filter(|r| r.strong_count() > 0)
                .count()
    }

    pub(crate) fn clear(&mut self) {
        self.validating.clear();
        self.records.clear();
        self.opening.clear();
    }

    /// The original requester can relinquish an unused capability, never a
    /// consumed grant or the replacement issued to an attachment recipient.
    pub(super) fn cancel_pending(&mut self, id: &str, owner: &str) -> bool {
        if self
            .records
            .get(id)
            .is_some_and(|record| record.owner_window == owner)
        {
            self.records.remove(id);
            return true;
        }
        false
    }

    pub(super) fn has_source(&self, source: LocalSource, now: Instant) -> bool {
        let valid = |r: &GrantRecord| r.source == source && r.expires_at_instant > now;
        self.records.values().any(valid)
            || self
                .opening
                .values()
                .filter_map(Weak::upgrade)
                .any(|record| valid(&record))
    }

    pub(crate) fn revoke_source(&mut self, source: LocalSource) {
        self.validating
            .retain(|item| item.ticket.upgrade().is_some_and(|v| v.source != source));
        self.records.retain(|_, r| r.source != source);
        self.opening
            .retain(|_, weak| weak.upgrade().is_some_and(|r| r.source != source));
    }

    pub(crate) fn revoke_owner(&mut self, owner: &str) -> usize {
        self.validating
            .retain(|item| item.ticket.upgrade().is_some_and(|v| v.owner != owner));
        let before = self.len();
        self.records.retain(|_, r| r.owner_window != owner);
        self.opening
            .retain(|_, weak| weak.upgrade().is_some_and(|r| r.owner_window != owner));
        before - self.len()
    }

    /// Retire pending selections for this source across *all* windows. An
    /// already-consumed grant may still be pinning the original file.
    pub(super) fn revoke_document(&mut self, source: LocalSource, path: &Path) -> usize {
        let mut retired: Option<Arc<Path>> = None;
        self.validating.retain_mut(|item| {
            let Some(ticket) = item.ticket.upgrade() else {
                return false;
            };
            if ticket.source == source && !item.retired.iter().any(|p| p.as_ref() == path) {
                if item.retired.len() >= MAX_PENDING_GRANTS {
                    return false;
                }
                item.retired
                    .push(retired.get_or_insert_with(|| Arc::from(path)).clone());
            }
            true
        });
        let keep = |r: &GrantRecord| r.source != source || r.canonical_path != path;
        let before = self.len();
        self.records.retain(|_, r| keep(r));
        self.opening
            .retain(|_, weak| weak.upgrade().is_some_and(|r| keep(&r)));
        before - self.len()
    }

    pub(crate) fn insert(
        &mut self,
        record: GrantRecord,
        now: Instant,
    ) -> Result<(), PreviewAccessError> {
        self.records.retain(|_, r| now < r.expires_at_instant);
        self.opening
            .retain(|_, weak| weak.upgrade().is_some_and(|r| now < r.expires_at_instant));
        if self.len() >= MAX_PENDING_GRANTS {
            return Err(super::too_large("too-many-grants"));
        }
        self.records.insert(record.grant_id.clone(), record);
        Ok(())
    }

    pub(crate) fn peek(
        &self,
        id: &str,
        owner: &str,
        generation: Option<&str>,
        now: Instant,
    ) -> Result<LocalGrantSummary, PreviewAccessError> {
        let record = self.records.get(id).ok_or_else(|| stale("grant-unknown"))?;
        if record.owner_window != owner {
            return Err(stale("grant-owner"));
        }
        if now >= record.expires_at_instant {
            return Err(stale("grant-expired"));
        }
        if generation != Some(record.profile_generation.as_str()) {
            return Err(stale("grant-generation"));
        }
        Ok(record.summary())
    }

    pub(crate) fn consume(
        &mut self,
        id: &str,
        owner: &str,
        generation: Option<&str>,
        now: Instant,
    ) -> Result<Arc<GrantRecord>, PreviewAccessError> {
        let record = self.records.get(id).ok_or_else(|| stale("grant-unknown"))?;
        // A caller from another window may not consume or burn the grant.
        if record.owner_window != owner {
            return Err(stale("grant-owner"));
        }
        if now >= record.expires_at_instant {
            self.records.remove(id);
            return Err(stale("grant-expired"));
        }
        if generation != Some(record.profile_generation.as_str()) {
            return Err(stale("grant-generation"));
        }
        let record = Arc::new(self.records.remove(id).expect("checked grant exists"));
        self.opening.insert(id.to_string(), Arc::downgrade(&record));
        Ok(record)
    }

    /// Must run under the same profile lock as the session installation.
    /// A matching label or generation alone cannot revive a revoked request.
    pub(crate) fn finish_open(
        &mut self,
        record: Arc<GrantRecord>,
        now: Instant,
    ) -> Result<GrantRecord, PreviewAccessError> {
        if !self
            .opening
            .get(&record.grant_id)
            .is_some_and(|weak| weak.ptr_eq(&Arc::downgrade(&record)))
        {
            return Err(stale("grant-revoked"));
        }
        self.opening.remove(&record.grant_id);
        if now >= record.expires_at_instant {
            return Err(stale("grant-expired"));
        }
        Arc::try_unwrap(record).map_err(|_| stale("grant-revoked"))
    }

    /// Rotate only the token and owner. Keep the exact authorized file,
    /// expiry and generation. The adapter checks both window roles.
    pub(crate) fn transfer(
        &mut self,
        id: &str,
        caller: &str,
        target: &str,
        request_id: &str,
        generation: Option<&str>,
        now: Instant,
        next_token: impl FnOnce() -> String,
    ) -> Result<String, PreviewAccessError> {
        let record = self.records.get(id).ok_or_else(|| stale("grant-unknown"))?;
        if record.owner_window != caller {
            return Err(stale("grant-owner"));
        }
        if caller.starts_with("plugin-")
            && (record.source != LocalSource::MailAttachment
                || record.request_id.as_deref() != Some(request_id)
                || record.read_only_reason.is_none())
        {
            return Err(super::policy("attachment-handoff-only"));
        }
        if now >= record.expires_at_instant
            || generation != Some(record.profile_generation.as_str())
        {
            return Err(stale("grant-expired"));
        }
        let mut record = self.records.remove(id).expect("checked grant exists");
        let token = next_token();
        record.grant_id = token.clone();
        record.owner_window = target.to_string();
        self.records.insert(token.clone(), record);
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fixture(path: &std::path::Path, now: Instant, id: &str) -> GrantRecord {
        let entry =
            super::super::validate_entry(&path.to_string_lossy(), LocalSource::Local).unwrap();
        GrantRecord {
            grant_id: id.into(),
            display_path: entry.display_path,
            canonical_path: entry.canonical_path,
            name: entry.name,
            source: LocalSource::Local,
            read_only_reason: None,
            owner_window: "main".into(),
            request_id: None,
            profile_generation: "generation-a".into(),
            issued_generation: 0,
            identity: entry.identity,
            root: entry.root,
            expires_at: 1000,
            expires_at_instant: now + Duration::from_secs(1),
        }
    }

    fn file(directory: &tempfile::TempDir) -> PathBuf {
        let path = directory.path().join("fixture.htm");
        std::fs::write(&path, b"<p>fixture</p>").unwrap();
        path
    }

    #[test]
    fn stale_owner_and_generation_cannot_burn_a_live_grant() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory);
        let now = Instant::now();
        let mut book = PendingGrants::default();
        book.insert(fixture(&path, now, "id"), now).unwrap();
        assert_eq!(
            book.consume("id", "other", Some("generation-a"), now)
                .unwrap_err()
                .detail,
            "grant-owner"
        );
        assert_eq!(
            book.consume("id", "main", Some("generation-b"), now)
                .unwrap_err()
                .detail,
            "grant-generation"
        );
        let summary = book.peek("id", "main", Some("generation-a"), now).unwrap();
        assert_eq!(
            summary.identity_key,
            book.consume("id", "main", Some("generation-a"), now)
                .unwrap()
                .identity_key()
        );
        assert_eq!(
            book.consume("id", "main", Some("generation-a"), now)
                .unwrap_err()
                .detail,
            "grant-unknown"
        );
    }

    #[test]
    fn expiry_order_and_capacity_are_deterministic() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory);
        let now = Instant::now();
        let mut book = PendingGrants::default();
        let template = fixture(&path, now, "id");
        for i in 0..MAX_PENDING_GRANTS {
            let mut record = template.clone();
            record.grant_id = i.to_string();
            book.insert(record, now).unwrap();
        }
        assert_eq!(
            book.insert(template.clone(), now).unwrap_err().detail,
            "too-many-grants"
        );
        let expired = now + Duration::from_secs(1);
        assert_eq!(
            book.consume("0", "other", Some("generation-a"), expired)
                .unwrap_err()
                .detail,
            "grant-owner"
        );
        assert_eq!(book.len(), MAX_PENDING_GRANTS);
        assert_eq!(
            book.peek("0", "main", Some("generation-a"), expired)
                .unwrap_err()
                .detail,
            "grant-expired"
        );
        assert_eq!(
            book.consume("0", "main", Some("generation-a"), expired)
                .unwrap_err()
                .detail,
            "grant-expired"
        );
        let mut fresh = template;
        fresh.expires_at_instant = expired + Duration::from_secs(1);
        book.insert(fresh, expired).unwrap();
        assert_eq!(book.len(), 1);
    }

    #[test]
    fn shell_transfer_cannot_renew_or_duplicate_a_pending_record() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory);
        let now = Instant::now();
        let mut book = PendingGrants::default();
        let mut record = fixture(&path, now, "original");
        record.issued_generation = 42;
        record.request_id = Some("first".into());
        let deadline = record.expires_at_instant;
        book.insert(record, now).unwrap();
        for (owner, generation, at) in [
            ("other", "generation-a", now),
            ("main", "generation-b", now),
            ("main", "generation-a", deadline),
        ] {
            assert!(
                book.transfer(
                    "original",
                    owner,
                    "child",
                    "route",
                    Some(generation),
                    at,
                    || panic!("refused transfer cannot issue a token"),
                )
                .is_err()
            );
        }
        book.transfer(
            "original",
            "main",
            "child",
            "route",
            Some("generation-a"),
            now + Duration::from_millis(999),
            || "replacement".into(),
        )
        .unwrap();
        assert_eq!(book.len(), 1);
        assert!(!book.cancel_pending("original", "main"));
        assert!(!book.cancel_pending("replacement", "main"));
        let moved = book.records.get("replacement").unwrap();
        assert_eq!(moved.issued_generation, 42);
        assert_eq!(moved.request_id.as_deref(), Some("first"));
        assert_eq!(moved.expires_at_instant, deadline);
        assert_eq!(
            book.consume("replacement", "child", Some("generation-a"), deadline)
                .unwrap_err()
                .detail,
            "grant-expired"
        );
    }

    #[test]
    fn attachment_move_preserves_receipt_and_rotates_owner_and_token() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory);
        let now = Instant::now();
        let mut book = PendingGrants::default();
        // The book receives already validated records. LocalService separately
        // enforces the real registered-temp authority for an attachment.
        let mut record = fixture(&path, now, "old");
        record.owner_window = "plugin-mail".into();
        record.source = LocalSource::MailAttachment;
        record.root = GrantRoot::SingleFile;
        record.request_id = Some("request".into());
        record.read_only_reason = Some("mail-attachment".into());
        let expected = record.identity_key();
        book.insert(record, now).unwrap();
        assert_eq!(
            book.transfer(
                "old",
                "plugin-mail",
                "main",
                "other",
                Some("generation-a"),
                now,
                || panic!("rejected handoff must not rotate token")
            )
            .unwrap_err()
            .detail,
            "attachment-handoff-only"
        );
        assert_eq!(
            book.transfer(
                "old",
                "plugin-mail",
                "main",
                "request",
                Some("generation-a"),
                now,
                || "new".into()
            )
            .unwrap(),
            "new"
        );
        assert!(
            book.peek("old", "plugin-mail", Some("generation-a"), now)
                .is_err()
        );
        let receipt = book.peek("new", "main", Some("generation-a"), now).unwrap();
        assert_eq!(receipt.identity_key, expected);
        assert_eq!(receipt.expires_at, 1000);
        assert_eq!(receipt.request_id.as_deref(), Some("request"));
        assert_eq!(receipt.read_only_reason.as_deref(), Some("mail-attachment"));
        assert!(
            book.peek("new", "plugin-mail", Some("generation-a"), now)
                .is_err()
        );
        let moved = book
            .consume("new", "main", Some("generation-a"), now)
            .unwrap();
        assert!(matches!(moved.root, GrantRoot::SingleFile));
        assert_eq!(moved.expires_at_instant, now + Duration::from_secs(1));
    }

    #[test]
    fn canonical_path_revocation_during_validation_only_expires_matching_sources() {
        let mut book = PendingGrants::default();
        let selected = Path::new("chosen.htm");
        let mut begin = |source| book.begin_validation("main", source, "profile", 7).unwrap();
        let late = begin(LocalSource::Local);
        let neighbor = begin(LocalSource::Local);
        let other_source = begin(LocalSource::Workspace);
        book.revoke_document(LocalSource::Local, selected);
        let later_selection = book
            .begin_validation("main", LocalSource::Local, "profile", 8)
            .unwrap();
        assert_eq!(
            book.finish_validation(late, selected).unwrap_err().detail,
            "preview-generation"
        );
        assert_eq!(
            book.finish_validation(neighbor, Path::new("other.htm"))
                .unwrap(),
            7
        );
        assert_eq!(book.finish_validation(other_source, selected).unwrap(), 7);
        assert_eq!(
            book.finish_validation(later_selection, selected).unwrap(),
            8
        );
    }

    #[test]
    fn consumed_grants_expire_remain_selectively_revocable_and_release_capacity() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory);
        let now = Instant::now();
        let mut book = PendingGrants::default();
        let mut start = |id: &str, source| {
            let mut grant = fixture(&path, now, id);
            grant.source = source;
            book.insert(grant, now).unwrap();
            book.consume(id, "main", Some("generation-a"), now).unwrap()
        };
        let mail = start("mail", LocalSource::MailAttachment);
        let ordinary = start("ordinary", LocalSource::Local);
        let expiring = start("expiring", LocalSource::Local);
        let abandoned = start("abandoned", LocalSource::Local);
        assert_eq!(book.len(), 4);
        drop(abandoned);
        assert_eq!(book.len(), 3);
        book.revoke_source(LocalSource::MailAttachment);
        assert_eq!(
            book.finish_open(mail, now).unwrap_err().detail,
            "grant-revoked"
        );
        assert_eq!(
            book.finish_open(ordinary, now).unwrap().grant_id,
            "ordinary"
        );
        assert_eq!(
            book.finish_open(expiring, now + Duration::from_secs(1))
                .unwrap_err()
                .detail,
            "grant-expired"
        );
        assert_eq!(book.len(), 0);
    }

    #[test]
    fn selective_revoke_and_clear_do_not_cross_owners_or_sources() {
        let directory = tempfile::tempdir().unwrap();
        let path = file(&directory);
        let now = Instant::now();
        let mut book = PendingGrants::default();
        let a = fixture(&path, now, "a");
        let mut b = fixture(&path, now, "b");
        b.owner_window = "other".into();
        let mut c = fixture(&path, now, "c");
        c.source = LocalSource::MailAttachment;
        for r in [a, b, c] {
            book.insert(r, now).unwrap();
        }
        book.revoke_source(LocalSource::MailAttachment);
        assert_eq!(book.len(), 2);
        assert_eq!(book.revoke_owner("main"), 1);
        assert!(book.peek("b", "other", Some("generation-a"), now).is_ok());
        book.clear();
        assert_eq!(book.len(), 0);
    }
}
