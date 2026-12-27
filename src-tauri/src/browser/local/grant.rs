//! One-time, short-lived local HTML grants.
//!
//! A grant binds the trusted caller's window label, profile generation,
//! source, canonical document path and file identity. It is consumed exactly
//! once, expires after 60 seconds, and is re-validated when consumed so a
//! path swapped after authorisation cannot be rendered. Temporary copies
//! (`remote-temp` / `mail-attachment`) grant only the owned file itself and
//! never use the shared temp directory as a root.

use crate::browser::model::{BrowserError, ErrorCode};
use crate::viewer::local_html::{self, PreviewAccessError, PreviewAccessKind};
pub(crate) use crate::viewer::local_html::{
    FileIdentity, GrantRoot, LocalSource, ValidatedEntry, is_link_like, object_key, open_entry,
};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;

pub(crate) const GRANT_TTL_MS: u64 = 60_000;
pub(crate) const MAX_PENDING_GRANTS: usize = 512;
const MAX_REASON_LEN: usize = 256;
const MAX_ID_LEN: usize = 128;

impl From<PreviewAccessError> for BrowserError {
    fn from(error: PreviewAccessError) -> Self {
        let (code, retry) = match error.kind {
            PreviewAccessKind::PolicyDenied => (ErrorCode::PolicyDenied, false),
            PreviewAccessKind::Unsupported => (ErrorCode::Unsupported, false),
            PreviewAccessKind::TooLarge => (ErrorCode::TooLarge, false),
            PreviewAccessKind::NotFound => (ErrorCode::NotFound, true),
            PreviewAccessKind::SourceChanged => (ErrorCode::SourceChanged, true),
        };
        Self::new(code, retry).detail(error.detail)
    }
}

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

/// Opaque consumed grant handed from `consume_grant` to `open`.
#[derive(Debug)]
pub struct LocalGrant {
    pub(crate) record: GrantRecord,
    pub(crate) root: std::sync::Arc<super::runtime::SessionRoot>,
}

#[allow(dead_code)] // opaque capability accessors for Core/tests
impl LocalGrant {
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

pub(crate) fn validate_entry(
    path: &str,
    source: LocalSource,
) -> Result<ValidatedEntry, BrowserError> {
    local_html::validate_entry(path, source).map_err(Into::into)
}

/// Validate request metadata shared by grants and tab operations.
pub(crate) fn validate_owner_window(owner_window: &str) -> Result<(), BrowserError> {
    if owner_window.is_empty()
        || owner_window.len() > MAX_ID_LEN
        || owner_window.chars().any(char::is_control)
    {
        return Err(policy("invalid-owner"));
    }
    Ok(())
}

pub(crate) fn validate_generation(profile_generation: &str) -> Result<(), BrowserError> {
    if profile_generation.is_empty()
        || profile_generation.len() > MAX_ID_LEN
        || profile_generation.chars().any(char::is_control)
    {
        return Err(policy("invalid-generation"));
    }
    Ok(())
}

pub(crate) fn validate_read_only_reason(
    reason: Option<&str>,
) -> Result<Option<String>, BrowserError> {
    match reason {
        None => Ok(None),
        Some(value)
            if value.is_empty()
                || value.len() > MAX_REASON_LEN
                || value.chars().any(char::is_control) =>
        {
            Err(policy("invalid-read-only-reason"))
        }
        Some(value) => Ok(Some(value.to_string())),
    }
}

pub(crate) fn clean_request_id(request_id: Option<&str>) -> Option<String> {
    request_id
        .filter(|value| {
            !value.is_empty() && value.len() <= MAX_ID_LEN && !value.chars().any(char::is_control)
        })
        .map(str::to_string)
}
pub(crate) fn policy(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
}

pub(crate) fn unsupported(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::Unsupported, false).detail(detail)
}

pub(crate) fn too_large(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::TooLarge, false).detail(detail)
}

pub(crate) fn not_found(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, true).detail(detail)
}

pub(crate) fn source_changed() -> BrowserError {
    BrowserError::new(ErrorCode::SourceChanged, true).detail("source-changed")
}

pub(crate) fn stale(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StaleOwner, true).detail(detail)
}
pub(crate) fn map_io_error(error: &std::io::Error) -> BrowserError {
    local_html::map_io_error(error).into()
}
pub(crate) fn map_access_error(error: &str) -> BrowserError {
    local_html::map_access_error(error).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn core_file_failure_preserves_legacy_envelope() {
        for (kind, code, retry) in [
            (
                PreviewAccessKind::PolicyDenied,
                ErrorCode::PolicyDenied,
                false,
            ),
            (
                PreviewAccessKind::Unsupported,
                ErrorCode::Unsupported,
                false,
            ),
            (PreviewAccessKind::TooLarge, ErrorCode::TooLarge, false),
            (PreviewAccessKind::NotFound, ErrorCode::NotFound, true),
            (
                PreviewAccessKind::SourceChanged,
                ErrorCode::SourceChanged,
                true,
            ),
        ] {
            let error: BrowserError = PreviewAccessError {
                kind,
                detail: "synthetic-detail",
            }
            .into();
            assert_eq!(error.code, code);
            assert_eq!(error.retryable, retry);
            assert_eq!(error.detail_id.as_deref(), Some("synthetic-detail"));
        }
    }
}
