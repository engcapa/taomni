//! Relocate only a sealed, locally verified partial. Never reopen its URL.
use super::super::publish::{DirIdentity, ResolvedTarget};
use super::super::state::TaskRecord;
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
};

struct Owned {
    path: PathBuf,
    dir: DirIdentity,
    file: File,
}
impl Owned {
    fn remove(&self) {
        if publish::verify_dir_identity(&self.dir).is_ok()
            && super::super::provenance::same_file(&self.file, &self.path)
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
pub(super) struct Relocation {
    old: Owned,
    new: Owned,
    committed: bool,
}
impl Relocation {
    pub fn commit(mut self) {
        self.committed = true;
        self.old.remove();
    }
}
impl Drop for Relocation {
    fn drop(&mut self) {
        if !self.committed {
            self.new.remove();
        }
    }
}
pub(super) fn stage(
    paths: &ProfilePaths,
    rec: &TaskRecord,
    r: &ResolvedTarget,
) -> Result<Option<Relocation>, BrowserError> {
    let original = rec
        .dir_identity
        .as_ref()
        .ok_or_else(|| BrowserError::storage("target-dir-changed"))?;
    let parent = publish::verify_dir_identity(original)?;
    if original == &r.dir_identity {
        return Ok(None);
    }
    let inspection = publish::inspect_partial(&rec.partial_path, &parent, &rec.id)?;
    if !inspection.exists || inspection.len != rec.received_bytes {
        return Err(BrowserError::storage("partial-changed"));
    }
    let source = crate::plugin::data_contract::open_regular(&rec.partial_path)
        .map_err(|_| BrowserError::storage("partial-identity"))?;
    publish::owned_regular(&source)?;
    super::super::private_parts::attest(paths, &rec.id, original, &source)?;
    let dest_parent = publish::verify_dir_identity(&r.dir_identity)?;
    let path = publish::partial_path_for(&dest_parent, &rec.id);
    let mut options = OpenOptions::new();
    options.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let file = if paths.private_browser() {
        super::super::private_parts::allocate(paths, &rec.id, &r.dir_identity)?
    } else {
        options
            .open(&path)
            .map_err(|_| BrowserError::storage("partial-create"))?
    };
    let mut guard = Relocation {
        old: Owned {
            path: rec.partial_path.clone(),
            dir: original.clone(),
            file: source,
        },
        new: Owned {
            path,
            dir: r.dir_identity.clone(),
            file,
        },
        committed: false,
    };
    let mut count = 0u64;
    let mut hash = Sha256::new();
    let mut bytes = vec![0; 256 * 1024];
    loop {
        let n = guard
            .old
            .file
            .read(&mut bytes)
            .map_err(|_| BrowserError::storage("partial-read"))?;
        if n == 0 {
            break;
        }
        count = count.saturating_add(n as u64);
        if count > rec.received_bytes {
            return Err(BrowserError::storage("partial-changed"));
        }
        guard
            .new
            .file
            .write_all(&bytes[..n])
            .map_err(|_| BrowserError::storage("partial-write"))?;
        hash.update(&bytes[..n]);
    }
    let digest = hex::encode(hash.finalize());
    if count != rec.received_bytes || rec.actual_sha256.as_deref() != Some(&digest) {
        return Err(BrowserError::new(ErrorCode::IntegrityFailed, false).detail("partial-changed"));
    }
    guard
        .new
        .file
        .sync_all()
        .map_err(|_| BrowserError::storage("partial-write"))?;
    publish::verify_dir_identity(&r.dir_identity)?;
    if !super::super::provenance::same_file(&guard.new.file, &guard.new.path) {
        return Err(BrowserError::storage("partial-identity"));
    }
    Ok(Some(guard))
}
