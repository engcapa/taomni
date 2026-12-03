use super::MAX_DOCUMENT_BYTES;
use super::document_target::{Snapshot, digest, io_error};
use super::filesystem::bounded_read;
use super::paths::ScopedRoot;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const INDEX: &str = "versions.json";
const MAX_INDEX_BYTES: u64 = 64 * 1024;
const RETAINED_VERSIONS: usize = 3;

#[derive(Debug)]
pub(super) struct DocumentBackups {
    root: ScopedRoot,
    versions: VersionIndex,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct VersionIndex {
    committed: Vec<Version>,
    pending: Option<Version>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Version {
    pub id: Uuid,
    pub old_digest: String,
    pub new_digest: String,
    pub previous_modified_at: u64,
    pub prepared_at: u64,
}

pub(crate) fn declared_location(slug: &str) -> String {
    format!("plugins/{slug}/data/document-versions")
}

impl DocumentBackups {
    pub(super) fn open(
        profile: &Path,
        slug: &str,
        schema: u32,
        path: &Path,
    ) -> Result<Self, String> {
        let profile = ScopedRoot::new(profile)?;
        let document = digest(path.as_os_str().as_encoded_bytes());
        let location = format!("{}/{schema}/{document}", declared_location(slug));
        profile.create_directory(&location)?;
        let root = ScopedRoot::new(&profile.path.join(&location))?;
        let versions = if root
            .path
            .join(INDEX)
            .try_exists()
            .map_err(|error| io_error("discover backup index", error))?
        {
            let bytes = bounded_read(&mut root.open(INDEX)?, MAX_INDEX_BYTES)?;
            parse_index(&bytes)?
        } else {
            VersionIndex::default()
        };
        Ok(Self { root, versions })
    }

    pub(super) fn list(&self) -> Vec<Version> {
        self.versions.committed.iter().rev().cloned().collect()
    }

    #[cfg(test)]
    pub(super) fn pending(&self) -> Option<&Version> {
        self.versions.pending.as_ref()
    }

    pub(super) fn recorded(&self, id: Uuid) -> Option<&Version> {
        self.versions
            .pending
            .iter()
            .chain(self.versions.committed.iter())
            .find(|version| version.id == id)
    }

    pub(super) fn reconcile(&mut self, disk_digest: &str) -> Result<(), String> {
        let Some(pending) = &self.versions.pending else {
            return Ok(());
        };
        if disk_digest == pending.new_digest {
            self.confirm()
        } else if disk_digest == pending.old_digest {
            self.cancel()
        } else {
            Err("uncertain: The disk version differs from both transaction versions".into())
        }
    }

    pub(super) fn prepare(
        &mut self,
        id: Uuid,
        old: &Snapshot,
        new_digest: String,
    ) -> Result<(), String> {
        if self.versions.pending.is_some() {
            return Err("uncertain: Previous write requires reconciliation".into());
        }
        self.ensure_blob(old)?;
        let next = VersionIndex {
            committed: self.versions.committed.clone(),
            pending: Some(Version {
                id,
                old_digest: old.digest.clone(),
                new_digest,
                previous_modified_at: old.modified_at,
                prepared_at: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            }),
        };
        self.publish(next)
    }

    pub(super) fn confirm(&mut self) -> Result<(), String> {
        let mut committed = self.versions.committed.clone();
        committed.push(
            self.versions
                .pending
                .clone()
                .ok_or("io: Missing prepared backup")?,
        );
        let obsolete = if committed.len() > RETAINED_VERSIONS {
            Some(committed.remove(0).old_digest)
        } else {
            None
        };
        self.publish(VersionIndex {
            committed,
            pending: None,
        })?;
        if let Some(hash) = obsolete {
            self.remove_unused_blob(&hash);
        }
        Ok(())
    }

    pub(super) fn cancel(&mut self) -> Result<(), String> {
        let Some(pending) = &self.versions.pending else {
            return Ok(());
        };
        let hash = pending.old_digest.clone();
        self.publish(VersionIndex {
            committed: self.versions.committed.clone(),
            pending: None,
        })?;
        self.remove_unused_blob(&hash);
        Ok(())
    }

    pub(super) fn read(&self, id: Uuid) -> Result<Vec<u8>, String> {
        let version = self
            .versions
            .committed
            .iter()
            .find(|version| version.id == id)
            .ok_or("conflict: The selected backup is no longer available")?;
        self.read_blob(&version.old_digest)
    }

    fn publish(&mut self, next: VersionIndex) -> Result<(), String> {
        let staged = format!(".versions-{}", Uuid::new_v4().simple());
        let bytes = serde_json::to_vec(&next)
            .map_err(|error| format!("io: Write backup index: {error}"))?;
        self.stage(&staged, INDEX, &bytes)?;
        self.versions = next;
        Ok(())
    }

    fn ensure_blob(&self, snapshot: &Snapshot) -> Result<(), String> {
        let filename = blob_name(&snapshot.digest);
        if self
            .root
            .path
            .join(&filename)
            .try_exists()
            .map_err(|error| io_error("discover original backup", error))?
        {
            self.read_blob(&snapshot.digest)?;
            return Ok(());
        }
        self.stage(
            &format!(".backup-{}", Uuid::new_v4().simple()),
            &filename,
            &snapshot.bytes,
        )
    }

    fn stage(&self, name: &str, target: &str, bytes: &[u8]) -> Result<(), String> {
        let result = (|| {
            let mut file = self
                .root
                .create(name)
                .map_err(|error| io_error("create backup staging file", error))?;
            file.write_all(bytes)
                .and_then(|()| file.sync_all())
                .map_err(|error| io_error("sync backup staging file", error))?;
            drop(file);
            self.root
                .replace_sibling(name, target)
                .map_err(|error| io_error("publish backup data", error))?;
            self.root
                .sync_directory()
                .map_err(|error| io_error("sync backup directory", error))
        })();
        if result.is_err() {
            self.root.remove_created(name);
        }
        result
    }

    fn read_blob(&self, hash: &str) -> Result<Vec<u8>, String> {
        let bytes = bounded_read(&mut self.root.open(&blob_name(hash))?, MAX_DOCUMENT_BYTES)?;
        if bytes.len() as u64 > MAX_DOCUMENT_BYTES || digest(&bytes) != hash {
            return Err("io: The backup's size or checksum did not verify".into());
        }
        Ok(bytes)
    }

    fn remove_unused_blob(&self, hash: &str) {
        if self
            .versions
            .committed
            .iter()
            .all(|version| version.old_digest != hash)
        {
            self.root.remove_created(&blob_name(hash));
        }
    }
}

fn parse_index(bytes: &[u8]) -> Result<VersionIndex, String> {
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return Err("io: Backup index exceeds its size limit".into());
    }
    let index: VersionIndex =
        serde_json::from_slice(bytes).map_err(|error| format!("io: Read backup index: {error}"))?;
    let valid_digest =
        |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
    if index.committed.len() > RETAINED_VERSIONS
        || index
            .committed
            .iter()
            .chain(index.pending.iter())
            .any(|version| !valid_digest(&version.old_digest) || !valid_digest(&version.new_digest))
    {
        return Err("io: Invalid backup index metadata".into());
    }
    Ok(index)
}

fn blob_name(hash: &str) -> String {
    format!("{hash}.original")
}
