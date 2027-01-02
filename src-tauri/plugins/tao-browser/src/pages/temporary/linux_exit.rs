//! A private profile that failed the final engine protocol stays quarantined.
//! A later host can retire it only with the original writer's independently
//! verified OS exit receipt. Never infer a generation from the path or from
//! the temporary directory's own JSON alone.
use super::{OWNER, Proof, Temporary, denied, key, validate_tree};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    os::unix::fs::{FileExt, MetadataExt},
    path::Path,
};
use uuid::Uuid;

const MARKER: &str = ".cef-owner";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(in crate::pages) struct Receipt {
    schema: u8,
    execution: Uuid,
    nonce: Uuid,
    profile: Proof,
    root: [u64; 2],
    marker: [u64; 2],
    owner: [u64; 2],
}

pub(super) struct Pending {
    receipt: Receipt,
    reaped: bool,
}

fn owned(meta: &fs::Metadata) -> io::Result<[u64; 2]> {
    if meta.uid() != unsafe { libc::getuid() } || meta.ino() == 0 || meta.mode() & 0o7022 != 0 {
        return Err(denied());
    }
    Ok([meta.dev(), meta.ino()])
}

fn regular(path: &Path) -> io::Result<[u64; 2]> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(denied());
    }
    owned(&meta)
}

impl Receipt {
    fn snapshot(path: &Path, generation: Uuid, execution: Uuid, nonce: Uuid) -> io::Result<Self> {
        let root = path.join("cef");
        let parent = path.parent().ok_or_else(denied)?;
        let profile = Temporary::verify(path.to_owned(), generation)?.proof;
        let marker = path.join(MARKER);
        if !super::ordinary(&root)
            || owned(&path.symlink_metadata()?)? != profile.directory
            || owned(&parent.symlink_metadata()?)? != key(parent)?
            || owned(&root.symlink_metadata()?)? != key(&root)?
            || marker.symlink_metadata()?.mode() & 0o777 != 0o600
            || [execution, nonce, profile.launch].iter().any(|id| {
                id.get_version() != Some(uuid::Version::Random)
                    || id.get_variant() != uuid::Variant::RFC4122
            })
        {
            return Err(denied());
        }
        for entry in fs::read_dir(path)? {
            let name = entry?.file_name();
            if name != "cef" && name != OWNER && name != MARKER {
                return Err(denied());
            }
        }
        Ok(Self {
            schema: 1,
            execution,
            nonce,
            profile,
            root: key(&root)?,
            marker: regular(&marker)?,
            owner: regular(&path.join(OWNER))?,
        })
    }

    fn current(&self, path: &Path, marker: &File) -> io::Result<()> {
        if owned(&marker.metadata()?)? != self.marker
            || Self::snapshot(path, self.profile.generation, self.execution, self.nonce)? != *self
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::pages) fn verify(
        path: &Path,
        marker: &File,
        nonce: Uuid,
        sealed: &[u8],
    ) -> io::Result<Self> {
        let receipt: Self = serde_json::from_slice(sealed).map_err(|_| denied())?;
        if receipt.nonce != nonce || serde_json::to_vec(&receipt)? != sealed {
            return Err(denied());
        }
        receipt.current(path, marker)?;
        validate_tree(&path.join("cef"))?;
        Ok(receipt)
    }

    pub(in crate::pages) fn clean(self, path: &Path) -> io::Result<()> {
        // Carry the original directory identities through the transfer from
        // the locked writer marker to the regular private cleanup mechanism.
        let current = Temporary::verify(path.to_owned(), self.profile.generation)?;
        if self.profile != current.proof
            || regular(&path.join(OWNER))? != self.owner
            || key(&path.join("cef"))? != self.root
        {
            return Err(denied());
        }
        current.clean_bound(Some(self.root))
    }
}

impl Temporary {
    pub(in crate::pages) fn prepare_exit(&self, execution: Uuid, nonce: Uuid) -> io::Result<()> {
        let mut pending = self.retirement.lock().map_err(|_| denied())?;
        *pending = None;
        let receipt = Receipt::snapshot(&self.path, self.proof.generation, execution, nonce)?;
        if receipt.profile != self.proof {
            return Err(denied());
        }
        *pending = Some(Pending {
            receipt,
            reaped: false,
        });
        Ok(())
    }

    pub(in crate::pages) fn reaped(&self, execution: Uuid) {
        if let Ok(mut locked) = self.retirement.lock()
            && let Some(pending) = locked.as_mut()
            && pending.receipt.execution == execution
        {
            pending.reaped = true;
        }
    }

    pub(in crate::pages) fn seal_exit(&self, marker: &File) -> io::Result<()> {
        let pending = self.retirement.lock().map_err(|_| denied())?;
        let receipt = &pending
            .as_ref()
            .filter(|p| p.reaped)
            .ok_or_else(denied)?
            .receipt;
        receipt.current(&self.path, marker)?;
        let mut token = [0; 36];
        marker.read_exact_at(&mut token, 0)?;
        if marker.metadata()?.len() != 36 || token != receipt.nonce.to_string().as_bytes() {
            return Err(denied());
        }
        // Only this one-use, quarantined marker can have a suffix. Its
        // original nonce and inode remain under the same exclusive lock.
        let bytes = serde_json::to_vec(receipt)?;
        marker.write_all_at(&bytes, 36)?;
        marker.sync_all()
    }
}
