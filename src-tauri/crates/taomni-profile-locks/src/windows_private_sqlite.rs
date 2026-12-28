//! SQLite opens the database by name and creates its own journals. Keep the
//! actual directory chain and primary file open without FILE_SHARE_DELETE.
//! Require private inheritance before SQLite can create any child. The SQLite
//! VFS owns journal lifetimes, so validate existing children without pinning
//! a journal across a checkpoint, rollback or close.
use super::*;

pub fn create_sqlite_directory(path: &Path) -> io::Result<()> {
    let identity = LogonIdentity::current()?;
    create_directory_with_descriptor(path, &identity.sqlite_directory_sddl())?;
    Root::open(path, true).map(drop)
}

struct Root {
    dir: ProfileDirectory,
    _parents: Vec<File>,
}

impl Root {
    fn open(path: &Path, write: bool) -> io::Result<Self> {
        use std::path::{Component, Prefix};
        if !path.is_absolute()
            || !matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(unsafe_object());
        }
        let mut parents = Vec::new();
        // Pin from the volume down, rejecting junctions at every level.
        let ancestors: Vec<_> = path.ancestors().skip(1).collect();
        for ancestor in ancestors.into_iter().rev().skip(1) {
            parents.push(open_directory(ancestor, false)?);
        }
        let dir = ProfileDirectory::open(path, write)?;
        let canonical = local_drive(&dir.handle)?;
        let requested = path.to_str().ok_or_else(unsafe_object)?.replace('/', "\\");
        if !canonical
            .to_str()
            .ok_or_else(unsafe_object)?
            .trim_start_matches(r"\\?\")
            .eq_ignore_ascii_case(requested.trim_start_matches(r"\\?\"))
        {
            return Err(unsafe_object());
        }
        let root = Self {
            dir,
            _parents: parents,
        };
        root.verify()?;
        Ok(root)
    }

    fn verify(&self) -> io::Result<()> {
        self.dir.verify_root()?;
        if !self
            .dir
            .identity
            .verify_sqlite_acl(self.dir.handle.as_handle(), true)
        {
            return Err(unsafe_object());
        }
        for ancestor in &self.dir._inheritance {
            if self
                .dir
                .identity
                .verified_ancestor_acl(ancestor.as_handle())
                .is_none()
            {
                return Err(unsafe_object());
            }
        }
        Ok(())
    }

    fn verify_file(&self, file: &File) -> io::Result<FileInformation> {
        let info = file_info(file, false)?;
        if !self.dir.identity.verify_sqlite_acl(file.as_handle(), false) {
            return Err(unsafe_object());
        }
        Ok(info)
    }

    fn existing(&self, name: &str, write: bool) -> io::Result<Option<File>> {
        let access = if write { READ | WRITE } else { READ };
        match self
            .dir
            .open_child(name, access, SHARE_READ | SHARE_WRITE, OPEN, None)
        {
            Ok(file) => {
                self.verify_file(&file)?;
                Ok(Some(file))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn open_primary(&self, name: &str, write: bool) -> io::Result<File> {
        if let Some(file) = self.existing(name, write)? {
            return Ok(file);
        }
        if !write {
            return Err(io::ErrorKind::NotFound.into());
        }
        let sd = Descriptor::from_sddl(&self.dir.identity.private_file_sddl())?;
        let file = self.dir.open_child(
            name,
            READ | WRITE,
            SHARE_READ | SHARE_WRITE,
            CREATE,
            Some(&sd),
        )?;
        self.verify_file(&file)?;
        Ok(file)
    }

    fn verify_named(&self, name: &str, pinned: &File) -> io::Result<()> {
        self.verify()?;
        let file = self.existing(name, false)?.ok_or_else(unsafe_object)?;
        let id = |i: FileInformation| (i.volume_serial_number, i.index_high, i.index_low);
        if id(self.verify_file(&file)?) != id(self.verify_file(pinned)?) {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn journals(&self, name: &str) -> io::Result<bool> {
        let mut any = false;
        for suffix in ["-journal", "-wal", "-shm"] {
            any |= self.existing(&format!("{name}{suffix}"), false)?.is_some();
        }
        Ok(any)
    }
}

pub struct PrivateWriter {
    file: File,
    name: String,
    root: Root,
}

impl PrivateWriter {
    pub fn open(path: &Path) -> io::Result<Self> {
        let (dir, name) = parts(path)?;
        let root = Root::open(dir, true)?;
        let file = root.open_primary(name, true)?;
        Ok(Self {
            root,
            file,
            name: name.into(),
        })
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn verify(&self) -> io::Result<()> {
        self.root.verify_named(&self.name, &self.file)
    }
}

pub struct PrivateSqlite {
    file: File,
    name: String,
    root: Root,
}

impl PrivateSqlite {
    pub fn open(path: &Path, write: bool) -> io::Result<Self> {
        let (parent, name) = parts(path)?;
        let root = Root::open(parent, write)?;
        if root.journals(name)? && root.existing(name, false)?.is_none() {
            return Err(unsafe_object());
        }
        let file = root.open_primary(name, write)?;
        let guard = Self {
            file,
            name: name.into(),
            root,
        };
        guard.verify()?;
        Ok(guard)
    }

    pub fn verify(&self) -> io::Result<()> {
        self.root.verify_named(&self.name, &self.file)?;
        self.root.journals(&self.name).map(drop)
    }
}
