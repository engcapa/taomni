//! Host-only binding for one managed Linux dispatch. A pathname or a
//! matching credential is not proof of ownership of a writable HOME.
use super::{
    FileIdentity, HomeBinding, OrchestrationError, credential_target, file_identity,
    private_directory, private_file, read_binding, unavailable, valid_dispatch_id,
};
use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, Metadata, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct DirectoryId {
    device: u64,
    inode: u64,
    // Stable through ordinary writes to a directory. Some supported
    // filesystems cannot return a birth time, even via statx.
    created: Option<(u64, u32)>,
}

impl DirectoryId {
    fn read(m: Metadata) -> Result<Self> {
        if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
            return Err(unavailable());
        }
        let created = m
            .created()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|time| (time.as_secs(), time.subsec_nanos()));
        Ok(Self {
            device: m.dev(),
            inode: m.ino(),
            created,
        })
    }
}

pub(super) struct Directory {
    path: PathBuf,
    object: File,
    id: DirectoryId,
}

impl Directory {
    pub(super) fn open(path: PathBuf) -> Result<Self> {
        private_directory(&path)?;
        let object = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(&path)
            .map_err(|_| unavailable())?;
        let id = DirectoryId::read(object.metadata().map_err(|_| unavailable())?)?;
        let current = Self { path, object, id };
        current.check()?;
        Ok(current)
    }

    pub(super) fn check(&self) -> Result<()> {
        private_directory(&self.path)?;
        if DirectoryId::read(self.object.metadata().map_err(|_| unavailable())?)? != self.id
            || DirectoryId::read(self.path.symlink_metadata().map_err(|_| unavailable())?)?
                != self.id
        {
            return Err(unavailable());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Location {
    dispatch: String,
    homes: DirectoryId,
    home: DirectoryId,
    bindings: DirectoryId,
}

pub(super) struct Directories {
    dispatch: String,
    homes: Directory,
    home: Directory,
    bindings: Directory,
    binding: PathBuf,
}

pub(super) fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(unavailable()),
    }
}

impl Directories {
    pub(super) fn open(profile: &Path, dispatch: &str) -> Result<Self> {
        if !valid_dispatch_id(dispatch) {
            return Err(unavailable());
        }
        let homes = Directory::open(profile.join("provider-homes"))?;
        let bindings = Directory::open(profile.join("provider-bindings"))?;
        let binding = bindings.path.join(format!("{dispatch}.json"));
        let home = Directory::open(homes.path.join(dispatch))?;
        let dirs = Self {
            dispatch: dispatch.into(),
            homes,
            home,
            bindings,
            binding,
        };
        dirs.check()?;
        Ok(dirs)
    }

    pub(super) fn check(&self) -> Result<()> {
        self.homes.check()?;
        self.bindings.check()?;
        self.home.check()
    }

    pub(super) fn location(&self) -> Location {
        Location {
            dispatch: self.dispatch.clone(),
            homes: self.homes.id.clone(),
            home: self.home.id.clone(),
            bindings: self.bindings.id.clone(),
        }
    }

    // A lease can rotate. A new HOME binding is never a replacement.
    pub(super) fn publish(&self, bytes: &[u8]) -> Result<()> {
        self.check()?;
        let mut temp =
            tempfile::NamedTempFile::new_in(&self.bindings.path).map_err(|_| unavailable())?;
        temp.write_all(bytes).map_err(|_| unavailable())?;
        temp.as_file().sync_all().map_err(|_| unavailable())?;
        self.check()?;
        let file = temp
            .persist_noclobber(&self.binding)
            .map_err(|_| unavailable())?;
        private_file(&self.binding)?;
        let saved = file_identity(&self.binding)?;
        let metadata = file.metadata().map_err(|_| unavailable())?;
        if saved.dev != metadata.dev()
            || saved.ino != metadata.ino()
            || saved.bytes != bytes.len() as u64
        {
            return Err(unavailable());
        }
        self.check()
    }
}

pub(super) struct BoundHome {
    dirs: Directories,
    revision: FileIdentity,
    pub(super) owner: HomeBinding,
}

impl BoundHome {
    pub(super) fn load(profile: &Path, dispatch: &str) -> Result<Self> {
        let dirs = Directories::open(profile, dispatch)?;
        let revision = file_identity(&dirs.binding)?;
        let owner = read_binding(&dirs.binding)?;
        // Earlier bindings did not identify the original directory. Do
        // not create a new association from whatever is at that name.
        if owner.location.as_ref() != Some(&dirs.location()) {
            return Err(unavailable());
        }
        let home = Self {
            dirs,
            revision,
            owner,
        };
        home.check()?;
        Ok(home)
    }

    pub(super) fn check(&self) -> Result<()> {
        self.dirs.check()?;
        self.check_record()
    }

    // Resolve only the provider's fixed login directory within the original
    // persisted HOME object, never through its current absolute pathname.
    // Other mounts (including same-device bind mounts) are not that HOME.
    pub(super) fn credential_parent(&self) -> Result<Option<File>> {
        let (dir, _) = credential_target(&self.owner.provider).ok_or_else(unavailable)?;
        let object = match openat2(
            &self.dirs.home.object,
            dir,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        ) {
            Ok(fd) => File::from(fd),
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            // No weaker pathname fallback when the kernel cannot prove this.
            Err(_) => return Err(unavailable()),
        };
        let meta = object.metadata().map_err(|_| unavailable())?;
        // Providers may create this child with their normal directory mode.
        // The enclosing HOME remains private, and its identity is bound.
        if !meta.is_dir()
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.dev() != self.dirs.home.id.device
        {
            return Err(unavailable());
        }
        Ok(Some(object))
    }

    pub(super) fn check_record(&self) -> Result<()> {
        self.dirs.bindings.check()?;
        let path = &self.dirs.binding;
        if file_identity(path)? != self.revision
            || read_binding(path)? != self.owner
            || file_identity(path)? != self.revision
        {
            return Err(unavailable());
        }
        Ok(())
    }
}
