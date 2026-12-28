//! One-time, short-lived local HTML grants.
//!
//! A grant binds the trusted caller's window label, profile generation,
//! source, canonical document path and file identity. It is consumed exactly
//! once, expires after 60 seconds, and is re-validated when consumed so a
//! path swapped after authorisation cannot be rendered. Temporary copies
//! (`remote-temp` / `mail-attachment`) grant only the owned file itself and
//! never use the shared temp directory as a root.

use crate::browser::model::{BrowserError, ErrorCode};
pub(crate) use crate::viewer::local_html::pending::GRANT_TTL_MS;
pub use crate::viewer::local_html::pending::LocalGrantSummary;
use crate::viewer::local_html::{self, PreviewAccessError, PreviewAccessKind};
pub(crate) use crate::viewer::local_html::{
    FileIdentity, LocalSource, ValidatedEntry, is_link_like, object_key,
};
impl From<PreviewAccessError> for BrowserError {
    fn from(error: PreviewAccessError) -> Self {
        let (code, retry) = match error.kind {
            PreviewAccessKind::PolicyDenied => (ErrorCode::PolicyDenied, false),
            PreviewAccessKind::Unsupported => (ErrorCode::Unsupported, false),
            PreviewAccessKind::TooLarge => {
                (ErrorCode::TooLarge, error.detail == "too-many-previews")
            }
            PreviewAccessKind::NotFound => (ErrorCode::NotFound, true),
            PreviewAccessKind::SourceChanged => (ErrorCode::SourceChanged, true),
            PreviewAccessKind::StaleOwner => (ErrorCode::StaleOwner, true),
        };
        Self::new(code, retry).detail(error.detail)
    }
}

pub type LocalGrant = local_html::access::ConsumedGrant<super::project::Authority>;

pub(crate) fn validate_entry(
    path: &str,
    source: LocalSource,
) -> Result<ValidatedEntry, BrowserError> {
    local_html::validate_entry(path, source).map_err(Into::into)
}

pub(crate) use local_html::access::validate_owner_window;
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
