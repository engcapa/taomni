//! One-time, short-lived local HTML grants.
//!
//! A grant binds the trusted caller's window label, profile generation,
//! source, canonical document path and file identity. It is consumed exactly
//! once, expires after 60 seconds, and is re-validated when consumed so a
//! path swapped after authorisation cannot be rendered. Temporary copies
//! (`remote-temp` / `mail-attachment`) grant only the owned file itself and
//! never use the shared temp directory as a root.

use crate::browser::model::{BrowserError, ErrorCode};
pub use crate::viewer::local_html::pending::LocalGrantSummary;
pub(crate) use crate::viewer::local_html::pending::{GRANT_TTL_MS, GrantRecord};
use crate::viewer::local_html::{self, PreviewAccessError, PreviewAccessKind};
pub(crate) use crate::viewer::local_html::{
    FileIdentity, LocalSource, ValidatedEntry, is_link_like, object_key, open_entry,
};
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
            PreviewAccessKind::StaleOwner => (ErrorCode::StaleOwner, true),
        };
        Self::new(code, retry).detail(error.detail)
    }
}

/// Opaque consumed grant handed from `consume_grant` to `open`.
#[derive(Debug)]
pub struct LocalGrant {
    pub(crate) record: std::sync::Arc<GrantRecord>,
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

pub(crate) fn stale(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StaleOwner, true).detail(detail)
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
            (PreviewAccessKind::StaleOwner, ErrorCode::StaleOwner, true),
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
