use super::MAX_DOCUMENT_BYTES;
use super::{
    document_target::{digest, io_error},
    filesystem::bounded_read,
    paths::ScopedRoot,
};
use crate::vault::{PDF_DRAFT_ENVELOPE_BYTES, Vault};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use zeroize::Zeroizing;

const FORMAT_VERSION: u32 = 1;
const SEALED_FORMAT_VERSION: u32 = 2;
const PLAIN_SUFFIX: &str = ".draft";
const SEALED_SUFFIX: &str = ".sealed-draft";
// A stored Office package can contain already-compressed images and video.
const MAX_COMPRESSED_BYTES: usize = MAX_DOCUMENT_BYTES as usize + (2 << 20);
const MAX_HEADER_BYTES: usize = 4096;
const MAX_DRAFTS: usize = 20;

pub(super) struct DraftStore {
    root: ScopedRoot,
    document: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftVersion {
    pub draft_id: Uuid,
    pub format_version: u32,
    pub base_digest: String,
    pub base_modified_at: u64,
    pub revision: u64,
    pub updated_at: u64,
    pub operations: u32,
    pub bytes: u32,
    pub checksum: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftEntry {
    pub draft_id: Uuid,
    pub version: Option<DraftVersion>,
    pub error: Option<String>,
}

pub(super) struct Checkpoint<'a> {
    pub draft_id: Uuid,
    pub base_digest: &'a str,
    pub base_modified_at: u64,
    pub revision: u64,
    pub operations: u32,
    pub candidate: &'a [u8],
}

pub(crate) fn declared_location(slug: &str) -> String {
    format!("plugins/{slug}/data/document-drafts")
}

pub(crate) fn is_protected_pdf_draft(path: &str) -> bool {
    path.starts_with("document-drafts/") && path.ends_with(SEALED_SUFFIX)
}

impl DraftStore {
    pub(super) fn open(
        profile: &Path,
        slug: &str,
        schema: u32,
        path: &Path,
    ) -> Result<Self, String> {
        let profile = ScopedRoot::new(profile)?;
        let document = digest(path.as_os_str().as_encoded_bytes());
        let location = format!("{}/{schema}", declared_location(slug));
        profile.create_directory(&location)?;
        let store = Self {
            root: ScopedRoot::new(&profile.path.join(location))?,
            document,
        };
        store.clean_stages()?;
        Ok(store)
    }

    pub(super) fn list(&self) -> Result<Vec<DraftEntry>, String> {
        let mut entries = Vec::new();
        for (document, draft_id) in self.slots()? {
            if document != self.document {
                continue;
            }
            let (version, error) = match self.header(draft_id) {
                Ok(version) => (Some(version), None),
                Err(error) => (None, Some(error)),
            };
            entries.push(DraftEntry {
                draft_id,
                version,
                error,
            });
        }
        entries.sort_by_key(|entry| {
            std::cmp::Reverse(entry.version.as_ref().map(|version| version.updated_at))
        });
        Ok(entries)
    }

    pub(super) fn persist(
        &self,
        checkpoint: Checkpoint<'_>,
        vault: Option<&Vault>,
        current: impl FnOnce() -> bool,
    ) -> Result<DraftVersion, String> {
        let Checkpoint {
            draft_id,
            base_digest,
            base_modified_at,
            revision,
            operations,
            candidate,
        } = checkpoint;
        if revision == 0 || operations == 0 || !valid_digest(base_digest) {
            return Err("conflict: Invalid draft revision or baseline".into());
        }
        if candidate.is_empty() || candidate.len() as u64 > MAX_DOCUMENT_BYTES {
            return Err(
                "too_large: Draft checkpoints must fit in 512 MiB before compression".into(),
            );
        }
        let protected = vault.is_some();
        let location = self.location(draft_id, protected);
        let checksum = digest(candidate);
        if self.exists(&self.location(draft_id, !protected))? {
            return Err("conflict: The draft's storage protection changed".into());
        }
        if self.exists(&location)? {
            let (previous, _) = self.read(draft_id, None, vault)?;
            if previous.revision > revision
                || (previous.revision == revision
                    && (previous.checksum != checksum || previous.operations != operations))
            {
                return Err("conflict: The draft revision was already recorded".into());
            }
            if previous.revision == revision && previous.base_digest == base_digest {
                return Ok(previous);
            }
        } else if self.slots()?.len() >= MAX_DRAFTS {
            return Err("too_large: This module already has 20 recoverable drafts".into());
        }

        let compressed = Zeroizing::new(
            zstd::stream::encode_all(Cursor::new(candidate), 3)
                .map_err(|error| io_error("compress document draft", error))?,
        );
        if compressed.len() > MAX_COMPRESSED_BYTES {
            return Err("too_large: Compressed document draft exceeds its storage budget".into());
        }
        let version = DraftVersion {
            draft_id,
            format_version: if vault.is_some() {
                SEALED_FORMAT_VERSION
            } else {
                FORMAT_VERSION
            },
            base_digest: base_digest.to_owned(),
            base_modified_at,
            revision,
            updated_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            operations,
            bytes: candidate.len() as u32,
            checksum,
        };
        let header = serde_json::to_vec(&version)
            .map_err(|error| format!("io: Serialize document draft: {error}"))?;
        let sealed = vault
            .map(|vault| vault.seal_pdf_draft(&self.context(&header), &compressed))
            .transpose()?;
        let payload = sealed.as_deref().unwrap_or(&compressed);
        let stage = format!(".draft-{}", Uuid::new_v4().simple());
        let result = (|| {
            let mut file = self
                .root
                .create(&stage)
                .map_err(|error| io_error("stage document draft", error))?;
            file.write_all(&(header.len() as u32).to_le_bytes())
                .and_then(|()| file.write_all(&header))
                .and_then(|()| file.write_all(payload))
                .and_then(|()| file.sync_all())
                .map_err(|error| io_error("sync document draft", error))?;
            drop(file);
            self.verify(&stage, draft_id, Some(revision), vault)?;
            if !current() {
                return Err("revoked: The document session has ended".into());
            }
            self.root
                .replace_sibling(&stage, &location)
                .map_err(|error| io_error("publish document draft", error))?;
            self.root
                .sync_directory()
                .map_err(|error| io_error("sync document draft directory", error))
        })();
        if result.is_err() {
            self.root.remove_created(&stage);
        }
        result?;
        Ok(version)
    }

    pub(super) fn read(
        &self,
        draft_id: Uuid,
        expected: Option<u64>,
        vault: Option<&Vault>,
    ) -> Result<(DraftVersion, Vec<u8>), String> {
        let (location, protected) = self.record(draft_id)?;
        let protection = if protected {
            Some(vault.ok_or("io: No Vault is available for the protected draft")?)
        } else {
            None
        };
        self.verify(&location, draft_id, expected, protection)
    }

    pub(super) fn remove(&self, draft_id: Uuid, expected: u64) -> Result<bool, String> {
        let (location, _) = self.record(draft_id)?;
        if !self.exists(&location)? || self.header(draft_id)?.revision != expected {
            return Ok(false);
        }
        self.root
            .unlink(&location)
            .map_err(|error| io_error("remove document draft", error))?;
        self.root
            .sync_directory()
            .map_err(|error| io_error("sync document draft directory", error))?;
        Ok(true)
    }

    fn verify(
        &self,
        location: &str,
        draft_id: Uuid,
        expected: Option<u64>,
        vault: Option<&Vault>,
    ) -> Result<(DraftVersion, Vec<u8>), String> {
        let mut file = self.root.open(location)?;
        let version = read_header(&mut file, draft_id)?;
        if expected.is_some_and(|revision| version.revision != revision) {
            return Err("conflict: The selected draft revision changed".into());
        }
        if (version.format_version == SEALED_FORMAT_VERSION) != vault.is_some() {
            return Err("io: The document draft protection does not match its module".into());
        }
        let limit = MAX_COMPRESSED_BYTES + vault.map_or(0, |_| PDF_DRAFT_ENVELOPE_BYTES);
        let payload = bounded_read(&mut file, limit as u64)?;
        if payload.len() > limit {
            return Err("too_large: The compressed draft exceeds its storage budget".into());
        }
        let compressed = if let Some(vault) = vault {
            let header = serde_json::to_vec(&version)
                .map_err(|error| format!("io: Serialize document draft: {error}"))?;
            vault.open_pdf_draft(&self.context(&header), &payload)?
        } else {
            Zeroizing::new(payload)
        };
        let decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed.as_slice()))
            .map_err(|error| io_error("open document draft", error))?;
        let mut bytes = Vec::new();
        decoder
            .take(u64::from(version.bytes) + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| io_error("decompress document draft", error))?;
        if bytes.len() != version.bytes as usize || digest(&bytes) != version.checksum {
            return Err("io: The draft's length or checksum did not verify".into());
        }
        Ok((version, bytes))
    }

    fn context(&self, header: &[u8]) -> Vec<u8> {
        let mut context = b"taomni/pdf-draft/v2\0".to_vec();
        context.extend_from_slice(self.document.as_bytes());
        context.extend_from_slice(header);
        context
    }

    fn header(&self, draft_id: Uuid) -> Result<DraftVersion, String> {
        let (location, _) = self.record(draft_id)?;
        read_header(&mut self.root.open(&location)?, draft_id)
    }

    fn location(&self, draft_id: Uuid, protected: bool) -> String {
        let suffix = if protected {
            SEALED_SUFFIX
        } else {
            PLAIN_SUFFIX
        };
        format!("{}-{}{suffix}", self.document, draft_id.simple())
    }

    fn record(&self, draft_id: Uuid) -> Result<(String, bool), String> {
        let sealed = self.location(draft_id, true);
        if self.exists(&sealed)? {
            Ok((sealed, true))
        } else {
            Ok((self.location(draft_id, false), false))
        }
    }

    fn exists(&self, location: &str) -> Result<bool, String> {
        self.root
            .path
            .join(location)
            .try_exists()
            .map_err(|error| io_error("find document draft", error))
    }

    fn slots(&self) -> Result<Vec<(String, Uuid)>, String> {
        let mut drafts = Vec::new();
        for entry in fs::read_dir(&self.root.path)
            .map_err(|error| io_error("list document drafts", error))?
        {
            let entry = entry.map_err(|error| io_error("list document drafts", error))?;
            let name = entry.file_name();
            let Some((document, id)) = name
                .to_str()
                .and_then(|name| {
                    name.strip_suffix(PLAIN_SUFFIX)
                        .or_else(|| name.strip_suffix(SEALED_SUFFIX))
                })
                .and_then(|name| name.split_once('-'))
            else {
                continue;
            };
            if valid_digest(document)
                && let Ok(id) = Uuid::parse_str(id)
            {
                drafts.push((document.to_owned(), id));
            }
            if drafts.len() > MAX_DRAFTS {
                return Err("too_large: The module draft directory exceeds its quota".into());
            }
        }
        Ok(drafts)
    }

    fn clean_stages(&self) -> Result<(), String> {
        let entries = fs::read_dir(&self.root.path)
            .map_err(|error| io_error("list document drafts", error))?;
        for entry in entries {
            let entry = entry.map_err(|error| io_error("list document drafts", error))?;
            let name = entry.file_name();
            if let Some(name) = name.to_str()
                && name
                    .strip_prefix(".draft-")
                    .is_some_and(|id| Uuid::parse_str(id).is_ok())
            {
                self.root.remove_created(name);
            }
        }
        Ok(())
    }
}

fn read_header(file: &mut impl Read, expected: Uuid) -> Result<DraftVersion, String> {
    let mut length = [0u8; 4];
    file.read_exact(&mut length)
        .map_err(|error| io_error("read document draft length", error))?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > MAX_HEADER_BYTES {
        return Err("io: Invalid document draft header size".into());
    }
    let mut header = vec![0; length];
    file.read_exact(&mut header)
        .map_err(|error| io_error("read document draft header", error))?;
    let version: DraftVersion = serde_json::from_slice(&header)
        .map_err(|error| format!("io: Invalid document draft header: {error}"))?;
    if !matches!(
        version.format_version,
        FORMAT_VERSION | SEALED_FORMAT_VERSION
    ) {
        return Err(
            "unsupported: This document draft was written by another format version".into(),
        );
    }
    if version.draft_id != expected
        || version.revision == 0
        || version.operations == 0
        || version.bytes == 0
        || u64::from(version.bytes) > MAX_DOCUMENT_BYTES
        || !valid_digest(&version.base_digest)
        || !valid_digest(&version.checksum)
    {
        return Err("io: Invalid document draft metadata".into());
    }
    Ok(version)
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[cfg(test)]
mod tests;
