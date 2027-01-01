//! Compare the actual active pointer, signed installation, and explicit
//! preference. A disabled placeholder, old uninstalled tree or catalog entry
//! is never sufficient. These sealed identities are never returned over IPC.
use super::{Result, Target, denied};
use crate::plugin::{
    PluginRegistry, data_contract, install::ActivePointer, valid_slug,
    verify::installed_proof_paths,
};
use serde::Deserializer as _;
use serde::de::{self, MapAccess, Visitor};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, File, OpenOptions},
    io::Read,
    path::Path,
};

type Sum = [u8; 32];
const MAX_NODES: usize = 4096;
const MAX_TREE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 192 * 1024 * 1024;
const MAX_PREFERENCES: u64 = 256 * 1024;

struct Unique;
impl<'de> Visitor<'de> for Unique {
    type Value = BTreeMap<String, bool>;
    fn expecting(&self, w: &mut fmt::Formatter<'_>) -> fmt::Result {
        w.write_str("a module state map")
    }
    fn visit_map<M: MapAccess<'de>>(
        self,
        mut map: M,
    ) -> std::result::Result<Self::Value, M::Error> {
        let mut out = BTreeMap::new();
        while let Some((key, value)) = map.next_entry::<String, bool>()? {
            if out.len() >= 2048
                || key.len() > 128
                || !valid_slug(&key)
                || out.insert(key, value).is_some()
            {
                return Err(de::Error::custom("invalid module preference"));
            }
        }
        Ok(out)
    }
}

pub(super) fn preferences(bytes: &[u8], target: Target) -> Result<(bool, Vec<u8>)> {
    set_preference(bytes, target, true)
}

// next is the complete, unambiguous canonical preferences map from an
// explicitly enabled source. A disabled or missing source is never extended.
pub(super) fn disabled(next: &[u8], target: Target) -> Result<Vec<u8>> {
    if !target.supports_disable() {
        return Err(denied());
    }
    let (enabled, bytes) = set_preference(next, target, false)?;
    if !enabled {
        return Err(denied());
    }
    Ok(bytes)
}

fn set_preference(bytes: &[u8], target: Target, enabled: bool) -> Result<(bool, Vec<u8>)> {
    if bytes.len() as u64 > MAX_PREFERENCES {
        return Err(denied());
    }
    let mut decode = serde_json::Deserializer::from_slice(bytes);
    let mut values = decode.deserialize_map(Unique)?;
    decode.end()?;
    let previous = values
        .insert(target.slug().to_owned(), enabled)
        .ok_or_else(denied)?;
    let next = serde_json::to_vec_pretty(&values)?;
    if next.len() as u64 > MAX_PREFERENCES {
        return Err(denied());
    }
    Ok((previous, next))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Version {
    active_version: String,
    previous_version: Option<String>,
    rollback_until: Option<u64>,
}

pub(super) fn pointer_matches(raw: &[u8], pointer: &ActivePointer, target: Target) -> bool {
    let Ok(version) = serde_json::from_slice::<Version>(raw) else {
        return false;
    };
    version.active_version == target.version()
        && version.previous_version.as_deref() != Some(target.version())
        && pointer.uninstalled.is_none()
        && pointer.active_version.as_deref() == Some(target.version())
        && pointer.previous_version == version.previous_version
        && version
            .rollback_until
            .is_none_or(|t| pointer.rollback_until == Some(t))
}

// Every file identity includes an object number and change information. Do
// not use a pathname, size, modification time, or identical bytes alone.
fn open(path: &Path, directory: bool) -> Result<File> {
    let check = |m: &fs::Metadata| {
        !data_contract::is_link(m) && if directory { m.is_dir() } else { m.is_file() }
    };
    if !check(&fs::symlink_metadata(path)?) {
        return Err(denied());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000 | if directory { 0x0200_0000 } else { 0 });
    }
    let file = options.open(path)?;
    if !check(&file.metadata()?) {
        return Err(denied());
    }
    Ok(file)
}

fn stamp(file: &File, directory: bool) -> Result<Sum> {
    let mut hash = Sha256::new();
    hash.update([u8::from(directory)]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata()?;
        if m.ino() == 0 || (!directory && m.nlink() != 1) {
            return Err(denied());
        }
        hash.update(m.dev().to_be_bytes());
        hash.update(m.ino().to_be_bytes());
        if !directory {
            hash.update(m.len().to_be_bytes());
            hash.update(m.mtime().to_be_bytes());
            hash.update(m.mtime_nsec().to_be_bytes());
            hash.update(m.ctime().to_be_bytes());
            hash.update(m.ctime_nsec().to_be_bytes());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let mut buf = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // SAFETY: the handle remains owned by file and the output is read only on success.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), buf.as_mut_ptr()) } == 0
        {
            return Err(denied());
        }
        let info = unsafe { buf.assume_init() };
        if info.dwFileAttributes & 0x400 != 0
            || (!directory && info.nNumberOfLinks != 1)
            || (info.nFileIndexLow == 0 && info.nFileIndexHigh == 0)
        {
            return Err(denied());
        }
        for word in [
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
            info.ftCreationTime.dwHighDateTime,
            info.ftCreationTime.dwLowDateTime,
        ] {
            hash.update(word.to_be_bytes());
        }
        if !directory {
            for word in [
                info.nFileSizeHigh,
                info.nFileSizeLow,
                info.ftLastWriteTime.dwHighDateTime,
                info.ftLastWriteTime.dwLowDateTime,
            ] {
                hash.update(word.to_be_bytes());
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        return Err(denied());
    }
    Ok(hash.finalize().into())
}

pub(super) fn directory(path: &Path) -> Result<Sum> {
    stamp(&open(path, true)?, true)
}

fn small(path: &Path, max: u64) -> Result<(Sum, Vec<u8>)> {
    let file = open(path, false)?;
    if file.metadata()?.len() > max {
        return Err(denied());
    }
    let first = stamp(&file, false)?;
    let mut data = Vec::new();
    (&file).take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max
        || first != stamp(&file, false)?
        || first != stamp(&open(path, false)?, false)?
    {
        return Err(denied());
    }
    let mut hash = Sha256::new();
    hash.update(first);
    hash.update(&data);
    Ok((hash.finalize().into(), data))
}

#[derive(PartialEq, Eq)]
pub(super) struct Registration {
    pub layout: Sum,
    pub preference: Sum,
    pub enabled: bool,
    pub next: Vec<u8>,
}

pub(super) fn registration(
    registry: &PluginRegistry,
    target: Target,
    lock: &File,
) -> Result<Registration> {
    let root = registry.root();
    let slug = target.slug();
    let module = root.join(slug);
    let mut layout = Sha256::new();
    for dir in [root.to_path_buf(), module.clone(), module.join("versions")] {
        layout.update(directory(&dir)?);
    }
    let original = stamp(lock, false)?;
    if stamp(
        &open(&root.join(crate::plugin::install::MUTATION_FILE), false)?,
        false,
    )? != original
    {
        return Err(denied());
    }
    layout.update(original);
    let (identity, pointer) = small(&module.join("active.json"), 16 * 1024)?;
    let installer = crate::plugin::install::ModuleInstaller::new(root);
    if !pointer_matches(&pointer, &installer.active_pointer(slug)?, target) {
        return Err(denied());
    }
    layout.update(identity);
    let (preference, bytes) = small(&registry.state_path(), MAX_PREFERENCES)?;
    let (enabled, next) = preferences(&bytes, target)?;
    Ok(Registration {
        layout: layout.finalize().into(),
        preference,
        enabled,
        next,
    })
}

struct Walk {
    entries: BTreeMap<String, Sum>,
    bytes: u64,
}

impl Walk {
    fn add(&mut self, root: &Path, path: &Path, depth: usize) -> Result<()> {
        if depth > 16 || self.entries.len() >= MAX_NODES {
            return Err(denied());
        }
        let relative = path
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.to_str())
            .ok_or_else(denied)?;
        let m = fs::symlink_metadata(path)?;
        if relative.len() > 1024 || data_contract::is_link(&m) {
            return Err(denied());
        }
        let file = open(path, m.is_dir())?;
        let id = stamp(&file, m.is_dir())?;
        if self.entries.insert(relative.to_owned(), id).is_some() {
            return Err(denied());
        }
        if m.is_dir() {
            for entry in fs::read_dir(path)? {
                self.add(root, &entry?.path(), depth + 1)?;
            }
        } else {
            self.bytes = self
                .bytes
                .checked_add(file.metadata()?.len())
                .filter(|n| *n <= MAX_TREE_BYTES)
                .ok_or_else(denied)?;
        }
        Ok(())
    }
}

pub(super) fn tree(root: &Path) -> Result<Sum> {
    directory(root)?;
    let (archive, signature) = installed_proof_paths(root);
    let proof = archive.parent().ok_or_else(denied)?;
    directory(proof)?;
    if fs::read_dir(proof)?.take(3).count() != 2
        || open(&archive, false)?.metadata()?.len() > MAX_ARCHIVE_BYTES
        || open(&signature, false)?.metadata()?.len() > 16 * 1024
    {
        return Err(denied());
    }
    let mut walk = Walk {
        entries: Default::default(),
        bytes: 0,
    };
    walk.add(root, root, 0)?;
    let mut digest = Sha256::new();
    for (key, identity) in walk.entries {
        digest.update((key.len() as u64).to_be_bytes());
        digest.update(key.as_bytes());
        digest.update(identity);
    }
    Ok(digest.finalize().into())
}

// The staged handle and its still-private name must designate precisely
// the bytes prepared for this approved change to the one preference.
pub(super) fn matches_stage(staged: &tempfile::NamedTempFile, expected: &[u8]) -> Result<()> {
    let id = stamp(staged.as_file(), false)?;
    let mut digest = Sha256::new();
    digest.update(id);
    digest.update(expected);
    let (named, bytes) = small(staged.path(), MAX_PREFERENCES)?;
    if named != <Sum>::from(digest.finalize()) || bytes != expected {
        return Err(denied());
    }
    Ok(())
}
