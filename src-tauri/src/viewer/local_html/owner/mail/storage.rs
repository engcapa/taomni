//! A single profile-local decision for the signed Mail HTML handoff.
//! The authority and its key sit outside backup mappings. The generation
//! inside the authenticated envelope changes before a restore is applied.
use super::{Result, storage_error};
use crate::{
    plugin::data_contract,
    runtime::local_key,
    vault::crypto::{self, NONCE_LEN},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};
use taomni_profile_locks::{ProfileRoot, ProfileStateLease, WaitControl};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const FILE: &str = ".mail-html-permission-v1.sealed";
const KEY: &str = ".mail-html-permission-v1.key";
const CONTEXT: &[u8] = b"taomni:core:taomni-plugin-mail:mail.attachment-preview:v1";
const LIMIT: u64 = 1024;

#[derive(Default, Debug, PartialEq, Eq, Clone)]
pub(super) struct Saved {
    revision: Option<String>,
    pub(super) allowed: bool,
}

impl Saved {
    pub(super) fn tag(&self) -> &str {
        self.revision.as_deref().unwrap_or("initial")
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    schema: u8,
    generation: String,
    revision: String,
    allowed: bool,
}

/// The stable profile-state inode serializes read/compare/publish across
/// desktop processes. Drop this guard before displaying any consent UI.
pub(super) struct Store<'a> {
    root: ProfileRoot,
    generation: &'a str,
    _lease: ProfileStateLease,
    saved: Saved,
}

impl<'a> Store<'a> {
    pub(super) fn acquire(data: &Path, generation: &'a str) -> Result<Self> {
        let root = ProfileRoot::prepare(data).map_err(|_| storage_error())?;
        let wait = WaitControl::new(Instant::now() + Duration::from_secs(5), &|| false);
        let lease = ProfileStateLease::acquire(&root, &wait).map_err(|_| storage_error())?;
        let saved = read(root.path(), generation)?;
        Ok(Self {
            root,
            generation,
            _lease: lease,
            saved,
        })
    }

    pub(super) fn saved(&self) -> &Saved {
        &self.saved
    }

    /// Stage the complete envelope before reacquiring the preview lifecycle.
    /// Dropping a superseded review leaves the previous decision untouched.
    pub(super) fn stage(&self, allowed: bool) -> Result<Staged<'_>> {
        let root = self.root.path();
        let key = Zeroizing::new(
            local_key::load_or_create(&root.join(KEY)).map_err(|_| storage_error())?,
        );
        let nonce = crypto::random_nonce();
        let row = Record {
            schema: 1,
            generation: self.generation.into(),
            revision: uuid::Uuid::new_v4().to_string(),
            allowed,
        };
        let plain = serde_json::to_vec(&row).map_err(|_| storage_error())?;
        let sealed = crypto::aead_encrypt_with_context(&key, &nonce, &plain, CONTEXT)
            .map_err(|_| storage_error())?;
        if (nonce.len() + sealed.len()) as u64 > LIMIT {
            return Err(storage_error());
        }
        let mut temp = NamedTempFile::new_in(root).map_err(|_| storage_error())?;
        temp.write_all(&nonce)
            .and_then(|_| temp.write_all(&sealed))
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| storage_error())?;
        Ok(Staged { temp, root })
    }
}

pub(super) struct Staged<'a> {
    temp: NamedTempFile,
    root: &'a Path,
}

impl Staged<'_> {
    pub(super) fn publish(self) -> Result<()> {
        self.temp
            .persist(self.root.join(FILE))
            .map_err(|_| storage_error())?;
        #[cfg(unix)]
        std::fs::File::open(self.root)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| storage_error())?;
        Ok(())
    }
}

fn read(root: &Path, generation: &str) -> Result<Saved> {
    let path = root.join(FILE);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Saved::default()),
        Ok(meta) if meta.len() <= LIMIT && data_contract::require_file(&meta).is_ok() => {}
        _ => return Err(storage_error()),
    }
    let mut buf = Vec::new();
    data_contract::open_regular(&path)
        .map_err(|_| storage_error())?
        .take(LIMIT + 1)
        .read_to_end(&mut buf)
        .map_err(|_| storage_error())?;
    if buf.len() as u64 > LIMIT {
        return Err(storage_error());
    }
    let (nonce, sealed) = buf
        .split_first_chunk::<NONCE_LEN>()
        .ok_or_else(storage_error)?;
    let key = Zeroizing::new(
        local_key::read(&root.join(KEY))
            .map_err(|_| storage_error())?
            .ok_or_else(storage_error)?,
    );
    let plain = crypto::aead_decrypt_with_context(&key, nonce, sealed, CONTEXT)
        .map_err(|_| storage_error())?;
    let record: Record = serde_json::from_slice(&plain).map_err(|_| storage_error())?;
    if record.schema != 1
        || uuid::Uuid::parse_str(&record.revision).is_err()
        || record.generation.is_empty()
    {
        return Err(storage_error());
    }
    if record.generation != generation {
        return Ok(Saved::default());
    }
    Ok(Saved {
        revision: Some(record.revision),
        allowed: record.allowed,
    })
}

#[cfg(test)]
mod tests;
