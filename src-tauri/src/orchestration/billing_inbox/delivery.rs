//! The correction ledger and subscription ledger share a private directory,
//! never a filename, cursor, purpose or authorization token. Paths are derived
//! exclusively from the authenticated source chosen by Core.
use super::{OrchestrationStore, Result, Source, invalid, source, stale, trust};
use crate::orchestration::{directory_identity, local_document, store::snapshot::Directory};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

struct Member {
    guard: Directory,
    path: PathBuf,
}

impl Member {
    fn open(profile: &Path, name: &str) -> Result<Option<Self>> {
        let root = profile.join("billing-inbox");
        match root.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(invalid()),
        }
        let path = root.join(name);
        let guard = Directory::open(&root).map_err(|_| invalid())?;
        if !guard.member(&path).map_err(|_| invalid())? {
            return Ok(None);
        }
        Ok(Some(Self { guard, path }))
    }

    fn read(&self, limit: usize) -> Result<Zeroizing<Vec<u8>>> {
        #[cfg(unix)]
        let bytes = {
            use crate::orchestration::{
                lease_renewal::source::read_private, provider_private::private_directory,
            };
            private_directory(self.path.parent().ok_or_else(invalid)?)?;
            Zeroizing::new(read_private(&self.path, limit).map_err(|_| invalid())?)
        };
        #[cfg(windows)]
        let bytes = Zeroizing::new(
            taomni_profile_locks::windows_private_files::read_private(&self.path, limit)
                .map_err(|_| invalid())?,
        );
        #[cfg(not(any(unix, windows)))]
        let bytes: Zeroizing<Vec<u8>> = return Err(invalid());
        self.guard.verify().map_err(|_| invalid())?;
        Ok(bytes)
    }

    // Correlate the named object across preview and confirmation, including
    // atomic replacement with a byte-identical copy. Only a fingerprint is
    // retained. No file handle is kept across user interaction.
    fn stamp(&self) -> Result<[u8; 32]> {
        let folder = self.path.parent().ok_or_else(invalid)?;
        if !self.guard.member(&self.path).map_err(|_| invalid())? {
            return Err(stale());
        }
        #[cfg(unix)]
        {
            use crate::orchestration::provider_private::{private_directory, private_file};
            private_directory(folder)?;
            private_file(&self.path)?;
        }
        let parent = directory_identity::directory_id(folder).map_err(|_| invalid())?;
        let (file, meta) = local_document::regular_file(&self.path).map_err(|_| invalid())?;
        let id = local_document::file_identity(&file).map_err(|_| invalid())?;
        #[cfg(unix)]
        let stamp = {
            use std::os::unix::fs::MetadataExt;
            json!([
                parent,
                id,
                meta.len(),
                meta.ctime(),
                meta.ctime_nsec(),
                meta.mtime(),
                meta.mtime_nsec()
            ])
        };
        #[cfg(windows)]
        let stamp = {
            use std::os::windows::fs::MetadataExt;
            json!([
                parent,
                id,
                meta.len(),
                meta.creation_time(),
                meta.last_write_time(),
                meta.file_attributes()
            ])
        };
        #[cfg(not(any(unix, windows)))]
        let stamp: Value = return Err(invalid());
        self.guard.verify().map_err(|_| invalid())?;
        Ok(Sha256::digest(stamp.to_string()).into())
    }
}

pub(super) fn correction_page(
    profile: &Path,
    source: &Source,
    sequence: u64,
    limit: usize,
) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let name = format!("{}-{}-{sequence:016}.jsonl", source.provider, source.alias);
    Member::open(profile, &name)?
        .map(|entry| entry.read(limit))
        .transpose()
}

// The catalog includes only trusted, previously bound native sessions. A
// correction cursor is independent and cannot select or suppress a report.
#[derive(PartialEq, Eq)]
pub struct Account(Source);

impl Account {
    pub fn catalog(s: &OrchestrationStore) -> Result<Value> {
        let items: Vec<Value> = source::candidates(s)?
            .into_values()
            .map(|source| Self(source).view())
            .collect();
        Ok(json!({"status":"sources","items":items}))
    }

    pub fn select(s: &OrchestrationStore, reference: &str) -> Result<Self> {
        source::candidates(s)?
            .remove(reference)
            .map(Self)
            .ok_or_else(stale)
    }

    pub fn view(&self) -> Value {
        json!({"provider":self.0.provider,"accountAlias":self.0.alias,"sourceRef":self.0.reference})
    }

    pub fn matches(&self, identity: &trust::Identity) -> bool {
        self.0.matches(identity)
    }

    pub fn report(&self, profile: &Path) -> Result<Option<Report>> {
        let name = format!("{}-{}.subscription.json", self.0.provider, self.0.alias);
        let Some(entry) = Member::open(profile, &name)? else {
            return Ok(None);
        };
        let stamp = entry.stamp()?;
        let bytes = entry.read(trust::MAX_ENVELOPE)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        let envelope = text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(text);
        if envelope.is_empty() || envelope.contains(['\r', '\n']) || stamp != entry.stamp()? {
            return Err(invalid());
        }
        let mut hasher = Sha256::new();
        hasher.update(b"taomni.subscription.file.v1\0");
        hasher.update(stamp);
        hasher.update(bytes.as_slice());
        Ok(Some(Report {
            entry,
            stamp,
            content: hasher.finalize().into(),
            envelope: Zeroizing::new(envelope.to_owned()),
        }))
    }
}

pub struct Report {
    entry: Member,
    stamp: [u8; 32],
    pub content: [u8; 32],
    pub envelope: Zeroizing<String>,
}

impl Report {
    pub fn check(&self) -> Result<()> {
        if self.entry.stamp()? != self.stamp {
            return Err(stale());
        }
        Ok(())
    }
}
