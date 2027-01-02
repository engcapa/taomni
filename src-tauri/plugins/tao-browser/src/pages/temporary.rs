//! One non-reusable directory per private or explicitly approved diagnostic
//! engine. The proof is outside Chromium's writable root. Neither a directory
//! name nor a dead socket alone is sufficient authority to delete data.
use super::contexts::{directory, ordinary};
use crate::store::{redirected, unique};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
pub(super) mod linux_exit;

pub(super) const VOLATILE: &str = "volatile";
const OWNER: &str = ".temporary-owner.json";
const RETIRED: &str = ".closed-owner.json";

fn denied() -> io::Error {
    io::Error::other("temporary-browser-profile-quarantined")
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Proof {
    schema: u8,
    launch: Uuid,
    generation: Uuid,
    directory: [u64; 2],
}

#[cfg(unix)]
fn key(path: &Path) -> io::Result<[u64; 2]> {
    use std::os::unix::fs::MetadataExt;
    let item = fs::symlink_metadata(path)?;
    if !item.is_dir() || item.ino() == 0 || item.mode() & 0o077 != 0 {
        return Err(denied());
    }
    Ok([item.dev(), item.ino()])
}

#[cfg(windows)]
fn key(path: &Path) -> io::Result<[u64; 2]> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, GetFileInformationByHandle,
    };
    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: a live directory handle and initialized output storage.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || !ordinary(path)
        || (info.nFileIndexHigh == 0 && info.nFileIndexLow == 0)
    {
        return Err(denied());
    }
    Ok([
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ])
}

pub(super) struct Temporary {
    path: PathBuf,
    proof: Proof,
    #[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
    retirement: std::sync::Mutex<Option<linux_exit::Pending>>,
}

fn validate_tree(path: &Path) -> io::Result<()> {
    let mut stack = vec![path.to_owned()];
    let mut budget = 100000usize;
    #[cfg(target_os = "linux")]
    let device = std::os::unix::fs::MetadataExt::dev(&path.symlink_metadata()?);
    while let Some(dir) = stack.pop() {
        if !ordinary(&dir) {
            return Err(denied());
        }
        for child in fs::read_dir(dir)? {
            budget = budget.checked_sub(1).ok_or_else(denied)?;
            let child = child?.path();
            let meta = fs::symlink_metadata(&child)?;
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.uid() != unsafe { libc::getuid() } || meta.dev() != device {
                    return Err(denied());
                }
            }
            if redirected(&meta) || child.canonicalize()? != child {
                return Err(denied());
            }
            if meta.is_dir() {
                stack.push(child);
            } else if !meta.is_file() || !unique(&File::open(child)?) {
                return Err(denied());
            }
        }
    }
    Ok(())
}

impl Temporary {
    pub(super) fn create(data: &Path, generation: Uuid) -> io::Result<Self> {
        let base = directory(data, VOLATILE)?;
        let launch = Uuid::new_v4();
        let path = base.join(launch.to_string());
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path)?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&path)?;
        if !ordinary(&path) || generation.is_nil() {
            return Err(denied());
        }
        let proof = Proof {
            schema: 1,
            launch,
            generation,
            directory: key(&path)?,
        };
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(target_os = "linux")]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(path.join(OWNER))?;
        serde_json::to_writer(&mut file, &proof).map_err(io::Error::other)?;
        file.sync_all()?;
        Ok(Self {
            path,
            proof,
            #[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
            retirement: Default::default(),
        })
    }
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    fn verify(path: PathBuf, generation: Uuid) -> io::Result<Self> {
        let proof = path.join(if path.join(RETIRED).try_exists()? {
            RETIRED
        } else {
            OWNER
        });
        if !ordinary(&path)
            || !path
                .parent()
                .is_some_and(|base| base.ends_with(VOLATILE) && ordinary(base))
            || !fs::symlink_metadata(&proof)
                .is_ok_and(|m| m.is_file() && !redirected(&m) && m.len() <= 1024)
            || proof.canonicalize()? != proof
        {
            return Err(denied());
        }
        let file = File::open(&proof)?;
        if !unique(&file) {
            return Err(denied());
        }
        let record: Proof = serde_json::from_reader(file).map_err(|_| denied())?;
        if record.schema != 1
            || record.generation != generation
            || generation.is_nil()
            || record.launch.get_version_num() != 4
            || !path.ends_with(record.launch.to_string())
            || record.directory != key(&path)?
        {
            return Err(denied());
        }
        Ok(Self {
            path,
            proof: record,
            #[cfg(all(target_os = "linux", feature = "posix-cef-candidate"))]
            retirement: Default::default(),
        })
    }

    // Called only after confirmed process-tree exit and marker retirement.
    pub(super) fn clean(&self) -> io::Result<()> {
        self.clean_bound(None)
    }

    fn clean_bound(&self, expected_root: Option<[u64; 2]>) -> io::Result<()> {
        let check = Self::verify(self.path.clone(), self.proof.generation)?;
        if check.proof != self.proof {
            return Err(denied());
        }
        let retired = self.path.join(RETIRED);
        if !retired.try_exists()? {
            if self.path.join(".cef-owner").try_exists()? {
                return Err(denied());
            }
            fs::rename(self.path.join(OWNER), &retired)?;
        }
        for item in fs::read_dir(&self.path)? {
            let item = item?;
            if item.file_name() != RETIRED && item.file_name() != "cef" {
                return Err(denied());
            }
        }
        let root = self.path.join("cef");
        if root.try_exists()? {
            validate_tree(&root)?;
            if key(&self.path)? != self.proof.directory
                || expected_root.is_some_and(|expected| key(&root).ok() != Some(expected))
            {
                return Err(denied());
            }
            fs::remove_dir_all(root)?;
        }
        fs::remove_file(retired)?;
        fs::remove_dir(&self.path)
    }
}

#[cfg(any(
    all(unix, feature = "posix-cef-candidate"),
    all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64"),
        any(test, feature = "windows-cef-candidate")
    )
))]
pub(super) fn retire_interrupted(path: &Path, generation: Uuid) -> io::Result<()> {
    if path.parent().is_some_and(|p| p.ends_with(VOLATILE)) {
        Temporary::verify(path.to_owned(), generation)?.clean()?;
    }
    Ok(())
}

// The retirement marker is published only after positive exit verification.
// Never infer a dead owner from an unavailable PID, a broken pipe or age.
pub(super) fn retry(data: &Path, clean: bool) -> io::Result<usize> {
    let base = data.join(VOLATILE);
    if !base.try_exists()? {
        return Ok(0);
    }
    if !ordinary(&base) {
        return Err(denied());
    }
    let mut pending = 0;
    for entry in fs::read_dir(base)? {
        let path = entry?.path();
        if !ordinary(&path)
            || super::id(
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default(),
            )
            .is_err()
        {
            pending += 1;
            continue;
        }
        let receipt = path.join(RETIRED);
        if !receipt.try_exists()? {
            if !path.join(".cef-owner").try_exists()? {
                pending += 1;
            }
            continue;
        }
        let attempt = || -> io::Result<()> {
            let meta = fs::symlink_metadata(&receipt)?;
            if !meta.is_file()
                || redirected(&meta)
                || meta.len() > 1024
                || receipt.canonicalize()? != receipt
            {
                return Err(denied());
            }
            let file = File::open(&receipt)?;
            if !unique(&file) {
                return Err(denied());
            }
            let proof: Proof = serde_json::from_reader(file).map_err(|_| denied())?;
            Temporary::verify(path.clone(), proof.generation)?.clean()
        };
        if !clean || attempt().is_err() {
            pending += 1;
        }
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stray_files_live_owners_and_reused_directory_names_are_never_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        let gen_id = Uuid::new_v4();
        let data = dir.path().canonicalize().unwrap();
        let session = Temporary::create(&data, gen_id).unwrap();
        let other = Temporary::create(&data, gen_id).unwrap();
        assert_ne!(session.path, other.path);
        for name in [".cef-owner", "unrecognized"] {
            let stray = session.path.join(name);
            fs::write(&stray, "unrelated").unwrap();
            assert!(session.clean().is_err());
            assert_eq!(fs::read_to_string(&stray).unwrap(), "unrelated");
            fs::remove_file(stray).unwrap();
        }
        assert!(Temporary::verify(other.path.clone(), Uuid::new_v4()).is_err());
        let root = directory(&session.path, "cef").unwrap();
        let original = data.join("private.txt");
        fs::write(&original, b"preserve").unwrap();
        fs::hard_link(&original, root.join("linked")).unwrap();
        assert!(session.clean().is_err());
        fs::remove_file(root.join("linked")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&original, root.join("redirect")).unwrap();
            assert!(session.clean().is_err());
            fs::remove_file(root.join("redirect")).unwrap();
        }
        fs::write(other.path.join(".cef-owner"), "active").unwrap();
        assert_eq!(retry(&data, false).unwrap(), 1);
        assert_eq!(retry(&data, true).unwrap(), 0);
        assert!(!session.path.exists());
        assert_eq!(fs::read(original).unwrap(), b"preserve");
        assert_eq!(
            fs::read_to_string(other.path.join(".cef-owner")).unwrap(),
            "active"
        );
        fs::remove_file(other.path.join(".cef-owner")).unwrap();
        other.clean().unwrap();
    }
}
