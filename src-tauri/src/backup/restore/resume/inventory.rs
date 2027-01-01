//! Inspect only the exact files authorized by the selected archive. A
//! missing intent by itself is neither evidence of ownership nor consent.
use super::{FAILED, Result};
use crate::{
    backup::{
        manifest::BackupManifest,
        restore::{PENDING_RESTORE_DIR, agent, paths::no_symlink_ancestors},
    },
    orchestration::store::snapshot::Directory,
    plugin::data_contract::{is_link, require_file},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_FILES: usize = 4096;
const MAX_NAMES: usize = 8192;
const MAX_TOTAL: u64 = 8 * 1024 * 1024 * 1024;

#[derive(PartialEq, Eq, Debug)]
enum Entry {
    Directory,
    File { bytes: u64, digest: String },
}

type Plan = BTreeMap<PathBuf, Entry>;

fn plan(archive: &BackupManifest) -> Result<(Plan, u64)> {
    if !agent::included(archive) || archive.files.len() > MAX_FILES {
        return Err(FAILED.into());
    }
    let mut total = 0u64;
    let mut paths = BTreeMap::new();
    let mut names = BTreeSet::new();
    for item in &archive.files {
        let name = &item.path;
        let relative = Path::new(name);
        let parts = relative.components().count();
        if !(1..=16).contains(&parts)
            || name.len() > 1024
            || name.contains(['\\', '\0', ':'])
            || name
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
            || !relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
            || !names.insert(name.to_lowercase())
            || item.sha256.len() != 64
            || !item
                .sha256
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
        {
            return Err(FAILED.into());
        }
        total = total
            .checked_add(item.size_bytes)
            .filter(|n| *n <= MAX_TOTAL)
            .ok_or(FAILED)?;
        if paths
            .insert(
                relative.to_owned(),
                Entry::File {
                    bytes: item.size_bytes,
                    digest: item.sha256.clone(),
                },
            )
            .is_some()
        {
            return Err(FAILED.into());
        }
        for parent in relative.ancestors().skip(1) {
            if !matches!(
                paths.entry(parent.to_owned()).or_insert(Entry::Directory),
                Entry::Directory
            ) {
                return Err(FAILED.into());
            }
        }
        if paths.len() > MAX_NAMES {
            return Err(FAILED.into());
        }
    }
    Ok((paths, total))
}

// Each digest covers the actual file or directory identity. Same-name
// replacements containing the same bytes still require a fresh review.
#[cfg(unix)]
fn object_identity(file: &File, dir: bool, stable_folder: bool) -> Result<Vec<u8>> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().map_err(|_| FAILED)?;
    if meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o022 != 0
        || meta.is_dir() != dir
        || !dir && (!meta.is_file() || meta.nlink() != 1)
    {
        return Err(FAILED.into());
    }
    if stable_folder {
        // Unlinking an authorized child changes directory timestamps.
        // Keep the device and inode. Directory::verify still checks access.
        return Ok([meta.dev(), meta.ino()]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect());
    }
    Ok([
        meta.dev(),
        meta.ino(),
        meta.mode() as u64,
        meta.ctime() as u64,
        meta.ctime_nsec() as u64,
        meta.mtime() as u64,
        meta.mtime_nsec() as u64,
        meta.len(),
    ]
    .into_iter()
    .flat_map(u64::to_le_bytes)
    .collect())
}

#[cfg(windows)]
fn object_identity(file: &File, dir: bool, stable_folder: bool) -> Result<Vec<u8>> {
    use std::os::windows::io::AsRawHandle;
    use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut raw = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: file owns the open handle and the buffer is initialized
    // only if Windows reports success.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), raw.as_mut_ptr()) } == 0 {
        return Err(FAILED.into());
    }
    let m = unsafe { raw.assume_init() };
    if m.dwFileAttributes & 0x400 != 0
        || (m.dwFileAttributes & 0x10 != 0) != dir
        || !dir && m.nNumberOfLinks != 1
        || m.nFileIndexHigh == 0 && m.nFileIndexLow == 0
    {
        return Err(FAILED.into());
    }
    if stable_folder {
        return Ok([
            m.dwVolumeSerialNumber,
            m.nFileIndexHigh,
            m.nFileIndexLow,
            m.ftCreationTime.dwHighDateTime,
            m.ftCreationTime.dwLowDateTime,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect());
    }
    Ok([
        m.dwVolumeSerialNumber,
        m.nFileIndexHigh,
        m.nFileIndexLow,
        m.dwFileAttributes,
        m.ftCreationTime.dwHighDateTime,
        m.ftCreationTime.dwLowDateTime,
        m.ftLastWriteTime.dwHighDateTime,
        m.ftLastWriteTime.dwLowDateTime,
        m.nFileSizeHigh,
        m.nFileSizeLow,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect())
}

#[cfg(not(any(unix, windows)))]
fn object_identity(_file: &File, _dir: bool, _stable_folder: bool) -> Result<Vec<u8>> {
    Err(FAILED.into())
}

fn identity(file: &File, dir: bool) -> Result<Vec<u8>> {
    object_identity(file, dir, false)
}

// Only use for comparing staged objects across a committed cleanup.
// Do not carry per-login evidence across processes or weaken the full
// directory checks used by the original resume inventory.
pub(in crate::backup::restore) fn cleanup_directory(path: &Path) -> Result<Vec<u8>> {
    object_identity(&open(path, true)?, true, true)
}

pub(in crate::backup::restore) fn cleanup_file(file: &File) -> Result<Vec<u8>> {
    identity(file, false)
}

fn open(path: &Path, dir: bool) -> Result<File> {
    no_symlink_ancestors(path).map_err(|_| FAILED)?;
    let meta = fs::symlink_metadata(path).map_err(|_| FAILED)?;
    if is_link(&meta) || meta.is_dir() != dir {
        return Err(FAILED.into());
    }
    if !dir {
        require_file(&meta).map_err(|_| FAILED)?;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(
            libc::O_CLOEXEC
                | libc::O_NONBLOCK
                | libc::O_NOFOLLOW
                | if dir { libc::O_DIRECTORY } else { 0 },
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Reparse points are checked on both the named path and handle.
        options.custom_flags(0x0020_0000 | if dir { 0x0200_0000 } else { 0 });
    }
    options.open(path).map_err(|_| FAILED.into())
}

fn digest(file: &mut File, bytes: u64) -> Result<String> {
    let mut source = file.take(bytes.checked_add(1).ok_or(FAILED)?);
    let mut buffer = zeroize::Zeroizing::new(vec![0u8; 64 * 1024]);
    let mut hash = Sha256::new();
    let mut count = 0;
    loop {
        let n = source.read(&mut buffer).map_err(|_| FAILED)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        hash.update(&buffer[..n]);
    }
    if count != bytes {
        return Err(FAILED.into());
    }
    Ok(hex::encode(hash.finalize()))
}

fn scan(root: &Path, paths: &Plan, with_content: bool) -> Result<String> {
    let mut state = Sha256::new();
    state.update(b"taomni.restore.unpaired.v1\0");
    let mut seen = BTreeSet::new();
    let pinned = Directory::open(root).map_err(|_| FAILED)?;
    for (relative, entry) in paths {
        let path = if relative.as_os_str().is_empty() {
            root.to_owned()
        } else {
            root.join(relative)
        };
        let dir = *entry == Entry::Directory;
        let mut file = open(&path, dir)?;
        let stamp = identity(&file, dir)?;
        let key = relative.to_str().ok_or(FAILED)?.replace('\\', "/");
        state.update((key.len() as u64).to_le_bytes());
        state.update(key.as_bytes());
        state.update([dir as u8]);
        state.update(&stamp);
        match entry {
            Entry::Directory => {
                let folder = Directory::open(&path).map_err(|_| FAILED)?;
                for child in fs::read_dir(&path).map_err(|_| FAILED)? {
                    let child = child.map_err(|_| FAILED)?;
                    let item = relative.join(child.file_name());
                    if !paths.contains_key(&item) || !seen.insert(item) {
                        return Err(FAILED.into());
                    }
                }
                folder.verify().map_err(|_| FAILED)?;
            }
            Entry::File {
                bytes,
                digest: expected,
            } => {
                let parent = Directory::open(path.parent().ok_or(FAILED)?).map_err(|_| FAILED)?;
                let current = || parent.member(&path).unwrap_or(false);
                if !current() || file.metadata().map_err(|_| FAILED)?.len() != *bytes {
                    return Err(FAILED.into());
                }
                let agent_pin = (key == agent::ARCHIVE)
                    .then(|| agent::inspect_archive_file(&path))
                    .transpose()
                    .map_err(|_| FAILED)?;
                if with_content && digest(&mut file, *bytes)? != *expected {
                    return Err(FAILED.into());
                }
                if let Some(pin) = agent_pin {
                    pin.verify().map_err(|_| FAILED)?;
                }
                if !current() {
                    return Err(FAILED.into());
                }
                state.update(expected.as_bytes());
            }
        }
        if identity(&file, dir)? != stamp || identity(&open(&path, dir)?, dir)? != stamp {
            return Err(FAILED.into());
        }
    }
    if seen.len() + 1 != paths.len() {
        return Err(FAILED.into());
    }
    pinned.verify().map_err(|_| FAILED)?;
    Ok(hex::encode(state.finalize()))
}

pub(super) fn inspect(profile: &Path, manifest: &BackupManifest) -> Result<(String, u64)> {
    let (plan, total) = plan(manifest)?;
    let root = profile.join(PENDING_RESTORE_DIR);
    let identity = scan(&root, &plan, true)?;
    if scan(&root, &plan, false)? != identity {
        return Err(FAILED.into());
    }
    Ok((identity, total))
}

// The Windows hint only describes the fixed Agent branch. An unverified
// manifest or a sidecar can never nominate a new file to change.
#[cfg(any(windows, test))]
pub(super) fn denial(
    archive: &BackupManifest,
    needs_review: impl FnOnce(u64) -> bool,
) -> &'static str {
    let Ok((paths, _)) = plan(archive) else {
        return FAILED;
    };
    let Some(Entry::File { bytes, .. }) = paths.get(Path::new(agent::ARCHIVE)) else {
        return FAILED;
    };
    if *bytes == 0
        || paths.keys().any(|path| {
            let name = path
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            name.strip_prefix(agent::ARCHIVE)
                .is_some_and(|suffix| matches!(suffix, "-wal" | "-shm" | "-journal"))
        })
    {
        return FAILED;
    }
    if needs_review(*bytes) {
        "AGENT_STAGING_PRIVACY_REVIEW_REQUIRED"
    } else {
        FAILED
    }
}
