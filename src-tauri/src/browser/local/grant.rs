//! One-time, short-lived local HTML grants.
//!
//! A grant binds the trusted caller's window label, profile generation,
//! source, canonical document path and file identity. It is consumed exactly
//! once, expires after 60 seconds, and is re-validated when consumed so a
//! path swapped after authorisation cannot be rendered. Temporary copies
//! (`remote-temp` / `mail-attachment`) grant only the owned file itself and
//! never use the shared temp directory as a root.

use crate::browser::model::{BrowserError, ErrorCode, LOCAL_HTML_LIMIT};
use crate::viewer::paths::{ScopedRoot, display, file_name};
#[cfg(test)]
use crate::viewer::{create_temp, release_temp};
use crate::viewer::{is_owned_temp, open_regular};
use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

pub(crate) const GRANT_TTL_MS: u64 = 60_000;
pub(crate) const MAX_PENDING_GRANTS: usize = 512;
const MAX_PATH_LEN: usize = 4096;
const MAX_REASON_LEN: usize = 256;
const MAX_ID_LEN: usize = 128;

/// Access source. Only temporary sources restrict the root to the file itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LocalSource {
    Local,
    RemoteTemp,
    MailAttachment,
    Workspace,
}

impl LocalSource {
    pub(crate) fn parse(raw: &str) -> Result<Self, BrowserError> {
        match raw {
            "local" => Ok(Self::Local),
            "remote-temp" => Ok(Self::RemoteTemp),
            "mail-attachment" => Ok(Self::MailAttachment),
            "workspace" => Ok(Self::Workspace),
            _ => Err(policy("invalid-source")),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::RemoteTemp => "remote-temp",
            Self::MailAttachment => "mail-attachment",
            Self::Workspace => "workspace",
        }
    }

    pub(crate) fn is_temp(self) -> bool {
        matches!(self, Self::RemoteTemp | Self::MailAttachment)
    }
}

/// Metadata identity of the entry document. Unix adds the inode pair so a
/// same-size, same-mtime replacement is still detected; other platforms use
/// size plus modification time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    len: u64,
    mtime_nanos: u128,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl FileIdentity {
    pub(crate) fn from_metadata(metadata: &fs::Metadata) -> Self {
        let mtime_nanos = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Self {
                len: metadata.len(),
                mtime_nanos,
                dev: metadata.dev(),
                ino: metadata.ino(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                len: metadata.len(),
                mtime_nanos,
            }
        }
    }

    /// Non-secret stable descriptor used for reuse comparisons.
    pub(crate) fn key(&self) -> String {
        #[cfg(unix)]
        {
            format!(
                "{}:{}:{}:{}",
                self.dev, self.ino, self.len, self.mtime_nanos
            )
        }
        #[cfg(not(unix))]
        {
            format!("{}:{}", self.len, self.mtime_nanos)
        }
    }
}

/// Filesystem root captured at grant time. Local documents may read siblings
/// and subdirectories of the entry's pinned parent; temporary copies only ever
/// expose the single owned file.
#[derive(Debug, Clone)]
pub(crate) enum GrantRoot {
    Directory { parent: PathBuf },
    SingleFile,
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

/// Result of validating a user-selected file before any grant exists.
#[derive(Debug)]
pub(crate) struct ValidatedEntry {
    pub display_path: String,
    pub canonical_path: PathBuf,
    pub name: String,
    pub identity: FileIdentity,
    pub root: GrantRoot,
}

impl ValidatedEntry {
    /// Memory-only binding for a reviewed registered attachment, never its contents.
    pub(crate) fn module_fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(
            format!("{:?}\0{:?}", self.canonical_path, self.identity).as_bytes(),
        ))
    }
}
pub(crate) fn validate_entry(
    path: &str,
    source: LocalSource,
) -> Result<ValidatedEntry, BrowserError> {
    if path.is_empty() || path.len() > MAX_PATH_LEN || path.chars().any(char::is_control) {
        return Err(policy("invalid-path"));
    }
    let raw = Path::new(path);
    if !raw.is_absolute()
        || raw
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(policy("invalid-path"));
    }
    let leaf = fs::symlink_metadata(raw).map_err(|error| map_io_error(&error))?;
    if is_link_like(&leaf) {
        return Err(policy("symlink"));
    }
    if !leaf.is_file() {
        return Err(policy("not-regular"));
    }
    let canonical = raw.canonicalize().map_err(|error| map_io_error(&error))?;
    let canonical_meta = fs::symlink_metadata(&canonical).map_err(|error| map_io_error(&error))?;
    if is_link_like(&canonical_meta) {
        return Err(policy("symlink"));
    }
    if !canonical_meta.is_file() {
        return Err(policy("not-regular"));
    }
    let extension = canonical
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(extension.as_deref(), Some("html" | "htm")) {
        return Err(unsupported("not-html"));
    }
    let name = canonical
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| policy("invalid-name"))?
        .to_string();
    if file_name(&name).is_err() {
        return Err(policy("invalid-name"));
    }
    let display_path = display(&canonical);
    let limit = LOCAL_HTML_LIMIT;
    if canonical_meta.len() > limit {
        return Err(too_large("html-too-large"));
    }
    // Opening verifies readability and catches FIFO/device races; the entry is
    // opened read-only and never written by preview code.
    let (_opened, _file, metadata) =
        open_regular(&display_path).map_err(|error| map_access_error(&error))?;
    if metadata.len() > limit {
        return Err(too_large("html-too-large"));
    }
    let identity = FileIdentity::from_metadata(&metadata);
    let root = if source.is_temp() {
        if !is_owned_temp(&canonical) {
            return Err(policy("temp-not-owned"));
        }
        GrantRoot::SingleFile
    } else {
        let parent = canonical
            .parent()
            .ok_or_else(|| policy("no-parent"))?
            .to_path_buf();
        let scoped = ScopedRoot::new(&parent).map_err(|error| map_access_error(&error))?;
        scoped
            .open(&name)
            .map_err(|error| map_access_error(&error))?;
        GrantRoot::Directory { parent }
    };
    Ok(ValidatedEntry {
        display_path,
        canonical_path: canonical,
        name,
        identity,
        root,
    })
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

pub(crate) fn is_link_like(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Windows junctions/reparse points are not always `is_symlink`.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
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
    if error.kind() == std::io::ErrorKind::NotFound {
        not_found("missing")
    } else {
        policy("permission")
    }
}

pub(crate) fn map_access_error(error: &str) -> BrowserError {
    let lowered = error.to_ascii_lowercase();
    if error.starts_with("not_found:") {
        not_found("missing")
    } else if error.starts_with("too_large:") {
        too_large("html-too-large")
    } else if lowered.contains("symlink")
        || lowered.contains("symbolic links")
        || lowered.contains("too many levels")
        || lowered.contains("reparse")
    {
        policy("symlink")
    } else if lowered.contains("not a regular file") {
        policy("not-regular")
    } else if error.starts_with("binary:") {
        unsupported("not-html")
    } else {
        policy("permission")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_parsing_accepts_only_documented_values() {
        for (raw, expected) in [
            ("local", LocalSource::Local),
            ("remote-temp", LocalSource::RemoteTemp),
            ("mail-attachment", LocalSource::MailAttachment),
            ("workspace", LocalSource::Workspace),
        ] {
            let parsed = LocalSource::parse(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(parsed.as_str(), raw);
        }
        assert!(LocalSource::parse("tmp").is_err());
        assert!(LocalSource::parse("").is_err());
        assert!(LocalSource::parse("local ").is_err());
        assert!(LocalSource::RemoteTemp.is_temp() && LocalSource::MailAttachment.is_temp());
        assert!(!LocalSource::Local.is_temp() && !LocalSource::Workspace.is_temp());
    }

    #[test]
    fn entry_validation_rejects_relative_parent_traversal_and_non_html() {
        let dir = tempfile::tempdir().unwrap();
        let html = dir.path().join("page.html");
        let text = dir.path().join("page.txt");
        fs::write(&html, b"<h1>ok</h1>").unwrap();
        fs::write(&text, b"plain").unwrap();
        assert_eq!(
            validate_entry("relative/page.html", LocalSource::Local)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("invalid-path")
        );
        let traversal = format!("{}/../page.html", dir.path().to_string_lossy());
        assert_eq!(
            validate_entry(&traversal, LocalSource::Local)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("invalid-path")
        );
        assert_eq!(
            validate_entry(&text.to_string_lossy(), LocalSource::Local)
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
        let entry = validate_entry(&html.to_string_lossy(), LocalSource::Local).unwrap();
        assert_eq!(entry.name, "page.html");
        assert!(matches!(entry.root, GrantRoot::Directory { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn entry_validation_rejects_symlink_leaf_and_non_owned_temp() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.html");
        let link = dir.path().join("link.html");
        fs::write(&real, b"<p>real</p>").unwrap();
        symlink(&real, &link).unwrap();
        assert_eq!(
            validate_entry(&link.to_string_lossy(), LocalSource::Local)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("symlink")
        );
        // A regular file outside the owned temp registry is never a temp copy.
        let temp_err =
            validate_entry(&real.to_string_lossy(), LocalSource::RemoteTemp).unwrap_err();
        assert_eq!(temp_err.code, ErrorCode::PolicyDenied);
        assert_eq!(temp_err.detail_id.as_deref(), Some("temp-not-owned"));
        let owned = create_temp("owned.html", b"<p>owned</p>").unwrap();
        let entry = validate_entry(&owned.path, LocalSource::RemoteTemp).unwrap();
        assert!(matches!(entry.root, GrantRoot::SingleFile));
        assert_eq!(entry.name, "owned.html");
        release_temp(&owned.path).unwrap();
    }

    #[test]
    fn entry_validation_enforces_the_20_mib_html_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.html");
        let file = fs::File::create(&path).unwrap();
        file.set_len(LOCAL_HTML_LIMIT + 1).unwrap();
        let error = validate_entry(&path.to_string_lossy(), LocalSource::Local).unwrap_err();
        assert_eq!(error.code, ErrorCode::TooLarge);
        assert_eq!(error.detail_id.as_deref(), Some("html-too-large"));
    }

    #[test]
    fn metadata_identity_changes_with_file_identity_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id.html");
        fs::write(&path, b"one").unwrap();
        let first = FileIdentity::from_metadata(&fs::metadata(&path).unwrap());
        let second = FileIdentity::from_metadata(&fs::metadata(&path).unwrap());
        assert_eq!(first, second);
        assert_eq!(first.key(), second.key());
        fs::write(&path, b"two-longer").unwrap();
        let changed = FileIdentity::from_metadata(&fs::metadata(&path).unwrap());
        assert_ne!(first, changed);
    }
}
