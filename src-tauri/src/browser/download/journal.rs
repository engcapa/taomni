//! Encrypted, atomically written download task log.
//!
//! Location: `<data>/browser/private/downloads/tasks.json` (0700 directory,
//! 0600 file, symlink/reparse rejected). The whole task payload — including
//! request URLs, owner windows and target paths — is sealed with the local
//! key through `browser::crypto`; only the envelope schema/timestamp stay
//! readable. Offers and decisions are intentionally never persisted.

use super::publish::{DirIdentity, TargetIdentity, ensure_private_dir, write_private_atomic};
use super::state::{TaskRecord, now_ms, owner_label};
use crate::browser::crypto::{open_text, seal_text};
use crate::browser::model::{BrowserError, DownloadState, DownloadTransport, ErrorCode};
use crate::runtime::paths::ProfilePaths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const CONTEXT: &str = "downloads.tasks";
const ENVELOPE_SCHEMA: u32 = 1;
const PAYLOAD_SCHEMA: u32 = 1;
const JOURNAL_FILE: &str = "tasks.json";
const MAX_JOURNAL_BYTES: u64 = 8 * 1024 * 1024;

fn storage(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StorageFailed, true).detail(detail)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema: u32,
    #[serde(rename = "updatedAt")]
    updated_at: u64,
    ciphertext: String,
}

pub(crate) enum LoadOutcome {
    /// No task log exists yet.
    Missing,
    Loaded(Vec<PersistedTask>),
    /// The local key is unavailable; the existing file was left untouched.
    KeyUnavailable(BrowserError),
    /// The log was written by a newer schema; it must not be overwritten.
    Unsupported(BrowserError),
    /// The envelope/ciphertext/JSON is damaged. The file is left untouched so
    /// `restore` can quarantine it instead of destroying evidence.
    Corrupt(BrowserError),
}

pub(crate) struct Journal {
    root: PathBuf,
}

impl Journal {
    pub(crate) fn new(paths: &ProfilePaths) -> Self {
        Self {
            root: crate::browser::paths::downloads_dir(paths),
        }
    }

    pub(crate) fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn file(&self) -> PathBuf {
        self.root.join(JOURNAL_FILE)
    }

    pub(crate) fn load(&self, paths: &ProfilePaths) -> LoadOutcome {
        match crate::browser::paths::ensure_beneath(&paths.data, &self.root, false) {
            Ok(false) => return LoadOutcome::Missing,
            Err(_) => return LoadOutcome::Unsupported(storage("journal-invalid")),
            Ok(true) => {}
        }
        let path = self.file();
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                if crate::plugin::data_contract::is_link(&meta) || !meta.is_file() {
                    return LoadOutcome::Unsupported(storage("journal-invalid"));
                }
                if meta.len() > MAX_JOURNAL_BYTES {
                    return LoadOutcome::Corrupt(storage("journal-corrupt"));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return LoadOutcome::Missing;
            }
            Err(_) => return LoadOutcome::Corrupt(storage("journal-unreadable")),
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return LoadOutcome::Missing;
            }
            Err(_) => return LoadOutcome::Corrupt(storage("journal-unreadable")),
        };
        let envelope: Envelope = match serde_json::from_slice(&bytes) {
            Ok(envelope) => envelope,
            Err(_) => return LoadOutcome::Corrupt(storage("journal-corrupt")),
        };
        if envelope.schema != ENVELOPE_SCHEMA {
            return LoadOutcome::Unsupported(storage("journal-schema"));
        }
        let plaintext = match open_text(paths, CONTEXT, &envelope.ciphertext) {
            Ok(plaintext) => plaintext,
            Err(error) => {
                if error
                    .detail_id
                    .as_deref()
                    .is_some_and(|detail| detail.starts_with("key-"))
                {
                    return LoadOutcome::KeyUnavailable(error);
                }
                tracing::warn!(
                    detail = error.detail_id.as_deref().unwrap_or("decrypt"),
                    "browser download journal could not be decrypted"
                );
                return LoadOutcome::Corrupt(storage("journal-corrupt"));
            }
        };
        let payload: JournalPayload = match serde_json::from_str(&plaintext) {
            Ok(payload) => payload,
            Err(_) => return LoadOutcome::Corrupt(storage("journal-corrupt")),
        };
        if payload.schema != 0 && payload.schema != PAYLOAD_SCHEMA {
            return LoadOutcome::Unsupported(storage("journal-schema"));
        }
        LoadOutcome::Loaded(payload.tasks)
    }

    /// Seal and atomically replace the task log. A key failure is returned so
    /// callers can refuse to create tasks instead of persisting plaintext.
    pub(crate) fn save(
        &self,
        paths: &ProfilePaths,
        tasks: &[PersistedTask],
    ) -> Result<(), BrowserError> {
        let payload = JournalPayload {
            schema: PAYLOAD_SCHEMA,
            tasks: tasks.to_vec(),
        };
        let plaintext =
            serde_json::to_string(&payload).map_err(|_| storage("journal-serialize"))?;
        let ciphertext = seal_text(paths, CONTEXT, &plaintext)?;
        let envelope = Envelope {
            schema: ENVELOPE_SCHEMA,
            updated_at: now_ms(),
            ciphertext,
        };
        let bytes = serde_json::to_vec(&envelope).map_err(|_| storage("journal-serialize"))?;
        crate::browser::paths::ensure_private_dir(paths, Some("downloads"))?;
        ensure_private_dir(&self.root)?;
        write_private_atomic(&self.root, JOURNAL_FILE, &bytes)
    }

    /// Move a damaged log aside so new tasks can be persisted without
    /// destroying the unreadable bytes. Returns the quarantine file name.
    pub(crate) fn quarantine(&self) -> Option<String> {
        let path = self.file();
        let stamp = now_ms();
        for attempt in 0..8u32 {
            let name = if attempt == 0 {
                format!("tasks.json.corrupt-{stamp}")
            } else {
                format!("tasks.json.corrupt-{stamp}-{attempt}")
            };
            let destination = self.root.join(&name);
            if destination.exists() {
                continue;
            }
            if std::fs::rename(&path, &destination).is_ok() {
                return Some(name);
            }
            return None;
        }
        None
    }
}

/// Path used by tests and diagnostics; never contains task data.
pub(crate) fn journal_file(paths: &ProfilePaths) -> PathBuf {
    crate::browser::paths::downloads_dir(paths).join(JOURNAL_FILE)
}

/// Persisted task record. Serialized JSON is encrypted as one payload by
/// `journal`; plaintext URLs/owner windows never appear in `tasks.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PersistedTask {
    pub id: String,
    #[serde(default)]
    pub transport: DownloadTransport,
    pub url: String,
    #[serde(default)]
    pub expected_final_url: Option<String>,
    #[serde(default)]
    pub anonymous_probe: bool,
    #[serde(default)]
    pub origin_method: Option<String>,
    #[serde(default)]
    pub engine_transfer_id: Option<String>,
    pub owner_window: String,
    pub target_path: String,
    pub file_name: String,
    #[serde(default)]
    pub tab_id: Option<String>,
    #[serde(default)]
    pub display_host: Option<String>,
    #[serde(default)]
    pub route: String,
    #[serde(default)]
    pub route_version: String,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub strong_etag: Option<String>,
    #[serde(default)]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub content_encoding: Option<String>,
    pub received_bytes: u64,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub expected_total: Option<u64>,
    #[serde(default)]
    pub offer_total: Option<u64>,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    #[serde(default)]
    pub digest_source: Option<String>,
    #[serde(default)]
    pub actual_sha256: Option<String>,
    #[serde(default)]
    pub checksum_kind: Option<String>,
    pub state: DownloadState,
    #[serde(default)]
    pub error: Option<BrowserError>,
    #[serde(default)]
    pub restart_reason: Option<String>,
    #[serde(default)]
    pub restarted: bool,
    #[serde(default)]
    pub route_changed: bool,
    #[serde(default)]
    pub overwrite: bool,
    pub partial_path: String,
    #[serde(default)]
    pub target_identity: Option<TargetIdentity>,
    #[serde(default)]
    pub dir_identity: Option<DirIdentity>,
    #[serde(default)]
    pub publish_pending: bool,
    #[serde(default)]
    pub retry_restarts: bool,
    #[serde(default)]
    pub can_cleanup: bool,
    pub task_version: u64,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub completed_at: Option<u64>,
    pub dedupe_key: String,
}

/// Expected shape for the journal worker to read/write tasks. Kept here so
/// tests can construct persisted fixtures without touching encryption.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JournalPayload {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub tasks: Vec<PersistedTask>,
}

impl TaskRecord {
    pub(crate) fn to_persisted(&self, owner_window: &str) -> PersistedTask {
        PersistedTask {
            id: self.id.clone(),
            transport: self.transport,
            url: self.url.clone(),
            anonymous_probe: self.anonymous_probe,
            expected_final_url: self.expected_final_url.clone(),
            origin_method: self.origin_method.clone(),
            engine_transfer_id: self.engine_transfer_id.clone(),
            owner_window: owner_label(Some(owner_window)),
            target_path: self.target_display.clone(),
            file_name: self.file_name.clone(),
            tab_id: self.tab_id.clone(),
            display_host: self.display_host.clone(),
            route: self.route.clone(),
            route_version: self.route_version.clone(),
            etag: self.etag.clone(),
            strong_etag: self.strong_etag.clone(),
            last_modified: self.last_modified.clone(),
            content_type: self.content_type.clone(),
            content_encoding: self.content_encoding.clone(),
            received_bytes: self.received_bytes,
            total_bytes: self.total_bytes,
            expected_total: self.expected_total,
            offer_total: self.offer_total,
            expected_sha256: self.expected_sha256.clone(),
            digest_source: self.digest_source.clone(),
            actual_sha256: self.actual_sha256.clone(),
            checksum_kind: self.checksum_kind.clone(),
            state: self.state,
            error: self.error.clone(),
            restart_reason: self.restart_reason.clone(),
            restarted: self.restarted,
            route_changed: self.route_changed,
            overwrite: self.overwrite,
            partial_path: self.partial_path.to_string_lossy().into_owned(),
            target_identity: self.target_identity.clone(),
            dir_identity: self.dir_identity.clone(),
            publish_pending: self.publish_pending,
            retry_restarts: self.retry_restarts,
            can_cleanup: self.can_cleanup,
            task_version: self.version,
            created_at: self.created_at,
            updated_at: self.updated_at,
            completed_at: self.completed_at,
            dedupe_key: self.dedupe_key.clone(),
        }
    }

    pub(crate) fn from_persisted(entry: PersistedTask) -> Result<(Self, String), String> {
        if entry.id.trim().is_empty()
            || !entry
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("invalid-task-id".into());
        }
        let target = PathBuf::from(&entry.target_path);
        if !target.is_absolute() || target.file_name().is_none() {
            return Err("invalid-target".into());
        }
        let target_display = entry.target_path.clone();
        let basename = target
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "invalid-target".to_string())?;
        if basename != entry.file_name {
            return Err("file-name-mismatch".into());
        }
        let partial_path = PathBuf::from(&entry.partial_path);
        let expected_partial = super::publish::partial_path_for(
            target
                .parent()
                .ok_or_else(|| "invalid-target".to_string())?,
            &entry.id,
        );
        if partial_path != expected_partial {
            return Err("partial-path-mismatch".into());
        }
        if entry.dedupe_key.trim().is_empty() {
            return Err("missing-dedupe-key".into());
        }
        let transport = entry.transport;
        let engine_transfer_id = entry
            .engine_transfer_id
            .filter(|id| super::engine::valid_transfer_id(id));
        if transport == DownloadTransport::EngineManaged && engine_transfer_id.is_none() {
            return Err("invalid-engine-transfer".into());
        }
        let record = Self {
            id: entry.id,
            transport,
            file_name: entry.file_name,
            target_path: target,
            target_display,
            partial_path,
            tab_id: entry.tab_id,
            display_host: entry.display_host,
            url: entry.url,
            anonymous_probe: entry.anonymous_probe,
            expected_final_url: entry.expected_final_url,
            origin_method: entry.origin_method,
            engine_transfer_id,
            dedupe_key: entry.dedupe_key,
            etag: entry.etag,
            strong_etag: entry.strong_etag,
            last_modified: entry.last_modified,
            content_type: entry.content_type,
            content_encoding: entry.content_encoding,
            expected_sha256: entry.expected_sha256,
            digest_source: entry.digest_source,
            actual_sha256: entry.actual_sha256,
            checksum_kind: entry.checksum_kind,
            expected_total: entry.expected_total,
            offer_total: entry.offer_total,
            received_bytes: entry.received_bytes,
            total_bytes: entry.total_bytes,
            bytes_per_second: None,
            eta_seconds: None,
            state: entry.state,
            error: entry.error,
            restart_reason: entry.restart_reason,
            restarted: entry.restarted,
            route_changed: entry.route_changed,
            route: entry.route,
            route_version: entry.route_version,
            overwrite: entry.overwrite,
            target_identity: entry.target_identity,
            dir_identity: entry.dir_identity,
            publish_pending: entry.publish_pending,
            retry_restarts: entry.retry_restarts,
            can_cleanup: entry.can_cleanup,
            created_at: entry.created_at,
            updated_at: entry.updated_at,
            completed_at: entry.completed_at,
            version: entry.task_version.max(1),
        };
        let owner = owner_label(Some(&entry.owner_window));
        Ok((record, owner))
    }
}

#[cfg(test)]
#[path = "tests/journal.rs"]
mod tests;
