//! Enumerate only direct children relative to a previously opened Unix root.
//! Never open a file, special node or link. The source identity is for
//! internal comparisons and must not be exposed through the desktop API.
use super::{ScopedRoot, file_name, open_at, safe_relative};
use rustix::fs::{AtFlags, Dir, FileType, statat};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Component,
    time::Instant,
};

pub(crate) struct DirectoryEntry {
    pub(crate) name: String,
    pub(crate) directory: bool,
    inode: u64,
}

pub(crate) struct DirectorySnapshot {
    pub(crate) entries: Vec<DirectoryEntry>,
    pub(crate) revision: [u8; 32],
}

impl ScopedRoot {
    fn pin_directory(&self, relative: &str) -> Option<Self> {
        let mut directory = self.directory.try_clone().ok()?;
        let dev = directory.metadata().ok()?.dev();
        let mut path = self.path.clone();
        if relative != "." {
            let sub = safe_relative(relative).ok()?;
            for component in sub.components() {
                let Component::Normal(name) = component else {
                    return None;
                };
                path.push(name);
                let part = CString::new(name.as_bytes()).ok()?;
                directory =
                    open_at(&directory, &part, libc::O_RDONLY | libc::O_DIRECTORY, 0).ok()?;
                if directory.metadata().ok()?.dev() != dev {
                    return None;
                }
            }
        }
        Some(Self { path, directory })
    }

    fn directory_identity(&self) -> Option<(u64, u64, i64, i64, i64, i64)> {
        let meta = self.directory.metadata().ok()?;
        (meta.is_dir() && meta.nlink() > 0).then(|| {
            (
                meta.dev(),
                meta.ino(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
            )
        })
    }

    pub(crate) fn directory_snapshot_exact_unix(
        &self,
        relative: &str,
        accept: impl Fn(&str) -> bool,
        deadline: Instant,
    ) -> Option<DirectorySnapshot> {
        let directory = self.pin_directory(relative)?;
        let root = self.directory_identity()?;
        let start = directory.directory_identity()?;
        if root.0 != start.0 {
            return None;
        }
        let mut entries = Vec::new();
        let mut count = 0usize;
        for raw in Dir::read_from(&directory.directory).ok()? {
            let entry = raw.ok()?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            count += 1;
            if count > 1024 || Instant::now() > deadline {
                return None;
            }
            let Ok(text) = name.to_str() else {
                continue;
            };
            if file_name(text).is_err() || text.starts_with('.') || !accept(text) {
                continue;
            }
            let metadata = statat(&directory.directory, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
            if metadata.st_dev as u64 != start.0 {
                continue;
            }
            let kind = FileType::from_raw_mode(metadata.st_mode);
            let is_directory = match kind {
                FileType::RegularFile if metadata.st_nlink == 1 => false,
                FileType::Directory if metadata.st_nlink > 0 => true,
                _ => continue,
            };
            let inode = metadata.st_ino as u64;
            if entry.ino() != inode || inode == 0 {
                return None;
            }
            entries.push(DirectoryEntry {
                name: text.to_owned(),
                directory: is_directory,
                inode,
            });
        }
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        if entries.windows(2).any(|pair| pair[0].name == pair[1].name)
            || !self.is_current_exact_unix().ok()?
            || !directory.is_current_exact_unix().ok()?
            || directory.directory_identity()? != start
            || self.directory_identity()? != root
            || Instant::now() > deadline
        {
            return None;
        }
        let mut digest = Sha256::new();
        digest.update(b"taomni.directory.v1\0");
        digest.update(serde_json::to_vec(&(root, start)).ok()?);
        for entry in &entries {
            digest.update(entry.inode.to_be_bytes());
            digest.update([u8::from(entry.directory)]);
            digest.update((entry.name.len() as u64).to_be_bytes());
            digest.update(entry.name.as_bytes());
        }
        Some(DirectorySnapshot {
            entries,
            revision: digest.finalize().into(),
        })
    }
}
