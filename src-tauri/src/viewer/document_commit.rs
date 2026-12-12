use super::{
    MAX_DOCUMENT_BYTES, document_access,
    document_backup::{self, DocumentBackups, Version},
    document_target::{DocumentTarget, Snapshot, digest},
    filesystem,
};
use crate::plugin::PluginRegistry;
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use uuid::Uuid;

mod drafts;
pub(crate) use drafts::DraftWrite;

const MAX_SESSIONS: usize = 128;
const MAX_RECEIPTS: usize = 16;

#[derive(Clone, Debug, Default)]
pub(crate) struct DocumentEdits(Arc<Mutex<HashMap<Uuid, Arc<Session>>>>);

#[derive(Debug)]
struct Session {
    window: String,
    slug: String,
    version: String,
    path: PathBuf,
    profile: PathBuf,
    schema: u32,
    kind: DocumentKind,
    original_write: bool,
    active: AtomicBool,
    edit: Mutex<Edit>,
}

#[derive(Debug)]
struct Edit {
    target: DocumentTarget,
    baseline: Snapshot,
    receipts: VecDeque<CommitReceipt>,
    last_revision: u64,
    draft_id: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommitReceipt {
    request_id: Uuid,
    revision: u64,
    old_digest: String,
    digest: String,
    modified_at: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EditInfo {
    lease: Uuid,
    digest: String,
    modified_at: u64,
    mime: String,
    recovery_error: Option<String>,
    draft_id: Option<Uuid>,
    original_write: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackupList {
    current_digest: String,
    modified_at: u64,
    versions: Vec<Version>,
    recovery_error: Option<String>,
}

pub(crate) struct DocumentOpen<'a> {
    pub open_limit: u64,
    pub window: &'a str,
    pub path: &'a str,
    pub slug: &'a str,
    pub version: &'a str,
    pub profile: &'a Path,
    pub protected: &'a [&'a Path],
}

#[derive(Clone, Copy, Debug)]
enum DocumentKind {
    Word,
    Excel,
    PowerPoint,
    Pdf,
    Drawio,
    Project,
}

impl DocumentKind {
    fn of(slug: &str, path: &Path) -> Result<Self, String> {
        let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
        match (slug, extension.to_str()) {
            ("taoffice-word", Some("docx")) => Ok(Self::Word),
            ("taoffice-excel", Some("xlsx")) => Ok(Self::Excel),
            ("taoffice-ppt", Some("pptx")) => Ok(Self::PowerPoint),
            ("taoffice-pdf", Some("pdf")) => Ok(Self::Pdf),
            ("taoffice-visio", Some("drawio")) => Ok(Self::Drawio),
            ("taoffice-project", Some("mppx")) => Ok(Self::Project),
            _ => Err("read_only: Original saving is unavailable for this format".into()),
        }
    }

    fn verify(self, bytes: &[u8]) -> Result<(), String> {
        let main_part = match self {
            Self::Word => "word/document.xml",
            Self::Excel => "xl/workbook.xml",
            Self::PowerPoint => "ppt/presentation.xml",
            Self::Drawio => return super::document_xml::DocumentXml::Drawio.verify(bytes),
            Self::Project => return super::document_xml::DocumentXml::Project.verify(bytes),
            // The signed PDF host checks the parsed document and reopens every
            // candidate. The core only checks the file envelope and target.
            Self::Pdf => {
                let header = &bytes[..bytes.len().min(1024)];
                let trailer = &bytes[bytes.len().saturating_sub(1024)..];
                return if header.windows(5).any(|window| window == b"%PDF-")
                    && trailer.windows(5).any(|window| window == b"%%EOF")
                {
                    Ok(())
                } else {
                    Err("read_only: Cannot verify the PDF file envelope".into())
                };
            }
        };
        let archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|_| "read_only: Cannot verify this Office package")?;
        let mut content_types = false;
        let mut main = false;
        for name in archive.file_names() {
            let name = name.map_err(|_| "read_only: Invalid Office package part name")?;
            if name.to_ascii_lowercase().starts_with("_xmlsignatures/") {
                return Err("read_only: The Office package bears a digital signature".into());
            }
            content_types |= name == "[Content_Types].xml";
            main |= name == main_part;
        }
        if !content_types || !main {
            return Err("read_only: Unexpected Office package format".into());
        }
        Ok(())
    }
}

pub(super) fn verify_converted_copy(slug: &str, path: &Path, bytes: &[u8]) -> Result<(), String> {
    DocumentKind::of(slug, path)?.verify(bytes)
}

impl DocumentEdits {
    pub(crate) fn open(
        &self,
        registry: &PluginRegistry,
        request: DocumentOpen<'_>,
    ) -> Result<(EditInfo, Vec<u8>), String> {
        registry.with_document_access(request.slug, request.version, |access| {
            let original = Path::new(request.path);
            let path = document_access::approved_path(
                registry,
                request.protected,
                request.path,
                request.slug,
                request.version,
            )?;
            if super::is_owned_temp(&path) {
                return Err("read_only: Temporary documents require a local copy".into());
            }
            let kind = DocumentKind::of(request.slug, &path)?;
            let _write = crate::workspace::viewer_io::serialize_file_write();
            let (target, mut baseline) =
                DocumentTarget::open(original, &path, request.open_limit, access.original)?;
            kind.verify(&baseline.bytes)?;
            let recovery_error = if access.original {
                DocumentBackups::open(request.profile, request.slug, access.schema, &path)?
                    .reconcile(&baseline.digest)
                    .err()
            } else {
                None
            };
            let lease = Uuid::new_v4();
            let draft_id = access.drafts.then_some(lease);
            let info = EditInfo {
                lease,
                digest: baseline.digest.clone(),
                modified_at: baseline.modified_at,
                mime: filesystem::mime(&path, &baseline.bytes),
                recovery_error,
                draft_id,
                original_write: access.original,
            };
            let bytes = std::mem::take(&mut baseline.bytes);
            let mut entries = self
                .0
                .lock()
                .map_err(|_| "io: Cannot register document session")?;
            if entries.len() >= MAX_SESSIONS {
                return Err("busy: Too many open document editors".into());
            }
            entries.insert(
                lease,
                Arc::new(Session {
                    window: request.window.into(),
                    slug: request.slug.into(),
                    version: request.version.into(),
                    path,
                    profile: request.profile.to_owned(),
                    schema: access.schema,
                    kind,
                    original_write: access.original,
                    active: AtomicBool::new(true),
                    edit: Mutex::new(Edit {
                        target,
                        baseline,
                        receipts: VecDeque::new(),
                        last_revision: 0,
                        draft_id,
                    }),
                }),
            );
            Ok((info, bytes))
        })
    }

    pub(crate) fn commit(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
        request_id: Uuid,
        revision: u64,
        bytes: Vec<u8>,
    ) -> Result<CommitReceipt, String> {
        if bytes.is_empty() || bytes.len() as u64 > MAX_DOCUMENT_BYTES {
            return Err("too_large: Save candidates must fit in 512 MiB".into());
        }
        self.with_session(registry, window, lease, |session, edit| {
            session.kind.verify(&bytes)?;
            let receipt = session.save(edit, request_id, revision, &bytes)?;
            session.clear_saved_draft(edit, receipt.revision);
            Ok(receipt)
        })
    }

    pub(crate) fn list_backups(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
    ) -> Result<BackupList, String> {
        self.with_session(registry, window, lease, |session, edit| {
            let current = edit.target.read()?;
            let mut backups = session.backups()?;
            let recovery_error = backups.reconcile(&current.digest).err();
            Ok(BackupList {
                current_digest: current.digest,
                modified_at: current.modified_at,
                versions: backups.list(),
                recovery_error,
            })
        })
    }

    pub(crate) fn read_backup(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
        backup: Uuid,
    ) -> Result<Vec<u8>, String> {
        self.with_session(registry, window, lease, |session, _| {
            session.backups()?.read(backup)
        })
    }

    pub(crate) fn restore(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
        backup: Uuid,
        expected: &str,
        request_id: Uuid,
    ) -> Result<CommitReceipt, String> {
        self.with_session(registry, window, lease, |session, edit| {
            if let Some(receipt) = edit
                .receipts
                .iter()
                .find(|receipt| receipt.request_id == request_id)
            {
                return Ok(receipt.clone());
            }
            if edit.baseline.digest != expected {
                return Err(
                    "conflict: The current document version changed after opening recovery".into(),
                );
            }
            let bytes = session.backups()?.read(backup)?;
            session.kind.verify(&bytes)?;
            session.save(edit, request_id, edit.last_revision + 1, &bytes)
        })
    }

    pub(crate) fn close(&self, window: &str, lease: Uuid) {
        self.revoke(|id, session| *id == lease && session.window == window);
    }

    pub(crate) fn close_window(&self, window: &str) {
        self.revoke(|_, session| session.window == window);
    }

    fn revoke(&self, revoke: impl Fn(&Uuid, &Session) -> bool) {
        if let Ok(mut entries) = self.0.lock() {
            entries.retain(|id, session| {
                if revoke(id, session) {
                    session.active.store(false, Ordering::Release);
                    false
                } else {
                    true
                }
            });
        }
    }

    fn with_session<T>(
        &self,
        registry: &PluginRegistry,
        window: &str,
        lease: Uuid,
        use_lease: impl FnOnce(&Session, &mut Edit) -> Result<T, String>,
    ) -> Result<T, String> {
        let entry = self
            .0
            .lock()
            .map_err(|_| "io: Cannot access document sessions")?
            .get(&lease)
            .filter(|entry| entry.window == window)
            .cloned()
            .ok_or("revoked: Document session has ended")?;
        registry.with_document_access(&entry.slug, &entry.version, |access| {
            if access.schema != entry.schema
                || (entry.original_write && !access.original)
                || !entry.active.load(Ordering::Acquire)
            {
                return Err("revoked: Document session has ended".into());
            }
            let mut edit = entry
                .edit
                .try_lock()
                .map_err(|_| "busy: Document save is running")?;
            let _write = crate::workspace::viewer_io::serialize_file_write();
            use_lease(&entry, &mut edit)
        })
    }
}

impl crate::plugin::ModuleCleanup for DocumentEdits {
    fn prepare_stop(&self, slug: &str) -> Result<(), String> {
        self.revoke(|_, session| session.slug == slug);
        Ok(())
    }
}

impl Session {
    fn backups(&self) -> Result<DocumentBackups, String> {
        if !self.original_write {
            return Err("read_only: This module saves copies of the original document".into());
        }
        DocumentBackups::open(&self.profile, &self.slug, self.schema, &self.path)
    }

    fn save(
        &self,
        edit: &mut Edit,
        request_id: Uuid,
        revision: u64,
        bytes: &[u8],
    ) -> Result<CommitReceipt, String> {
        let output_digest = digest(bytes);
        if let Some(receipt) = edit
            .receipts
            .iter()
            .find(|receipt| receipt.request_id == request_id)
        {
            return if receipt.revision == revision && receipt.digest == output_digest {
                Ok(receipt.clone())
            } else {
                Err(
                    "conflict: A save request ID was reused for a different revision or payload"
                        .into(),
                )
            };
        }
        if revision <= edit.last_revision || revision > (1u64 << 53) - 1 {
            return Err("conflict: Stale editor revision".into());
        }
        let observed = edit.target.read()?;
        let old_digest = edit.baseline.digest.clone();
        let mut backups = self.backups()?;
        let recovered = backups.recorded(request_id).is_some_and(|record| {
            record.new_digest == output_digest
                && record.old_digest == old_digest
                && observed.digest == output_digest
        });
        backups.reconcile(&observed.digest)?;
        if recovered {
            edit.baseline = observed;
        } else {
            edit.target.matches(&edit.baseline, &observed)?;
            if output_digest != observed.digest {
                backups
                    .prepare(request_id, &observed, output_digest.clone())
                    .map_err(|error| format!("backup_failed: {error}"))?;
                let result = edit
                    .target
                    .replace(&observed, bytes, || self.active.load(Ordering::Acquire));
                match result {
                    Ok(value) => {
                        backups.confirm().map_err(|error| {
                            format!("uncertain: Commit confirmation failed: {error}")
                        })?;
                        edit.baseline = value;
                    }
                    Err(error) => {
                        if !error.starts_with("uncertain:") {
                            backups.cancel().map_err(|failure| {
                                format!(
                                    "uncertain: Cannot clear the interrupted transaction: {failure}"
                                )
                            })?;
                        }
                        return Err(error);
                    }
                }
            }
        }
        edit.baseline.bytes = Vec::new();
        let receipt = CommitReceipt {
            request_id,
            revision,
            old_digest,
            digest: output_digest,
            modified_at: edit.baseline.modified_at,
        };
        edit.last_revision = revision;
        if edit.receipts.len() == MAX_RECEIPTS {
            edit.receipts.pop_front();
        }
        edit.receipts.push_back(receipt.clone());
        Ok(receipt)
    }
}

pub(crate) fn pack_info(info: &impl Serialize, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let info = serde_json::to_vec(info)
        .map_err(|error| format!("io: Encode document metadata: {error}"))?;
    let mut payload = Vec::with_capacity(4 + info.len() + bytes.len());
    payload.extend((info.len() as u32).to_le_bytes());
    payload.extend(info);
    payload.extend(bytes);
    Ok(payload)
}

#[cfg(test)]
#[path = "document_commit_tests.rs"]
mod tests;
