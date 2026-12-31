//! The Agent SQLite family shares its parent with the desktop stores.
//! Changing that parent also requires three pinned, read-only markers.
//! No enumeration, payload reads or recursive ACL propagation.
use super::*;
use profile_approval::{ACL_ACCESS, Proof};

pub(super) struct DirectoryReview {
    pub(super) change: bool,
    directory: File,
    proof: Proof,
    markers: Vec<(File, Proof)>,
}

impl DirectoryReview {
    pub(super) fn pin(path: &Path, root: &Root, include_root: bool) -> io::Result<Self> {
        let directory = if include_root {
            if path.parent().and_then(Path::parent).is_none() {
                return Err(unsafe_object());
            }
            OpenOptions::new()
                .access_mode(READ | 0x20)
                .share_mode(SHARE_READ)
                .custom_flags(DIRECTORY_HANDLE_FLAGS)
                .open(path)?
        } else {
            root.verify()?;
            root.dir.handle.try_clone()?
        };
        let proof = Proof::read(root, &directory, true)?;
        let change = !root
            .dir
            .identity
            .verify_sqlite_acl(directory.as_handle(), true);
        if change && !include_root {
            return Err(unsafe_object());
        }
        let mut markers = Vec::new();
        if include_root {
            for name in ["taomni.db", "notes.db", "vault.db"] {
                let file = root.dir.open_child(name, READ, 0, OPEN, None)?;
                let marker = Proof::read(root, &file, false)?;
                markers.push((file, marker));
            }
        }
        let result = Self {
            change,
            directory,
            markers,
            proof,
        };
        result.recheck(root)?;
        Ok(result)
    }

    #[cfg(test)]
    pub(super) fn review_pins(&self) -> impl Iterator<Item = &File> {
        std::iter::once(&self.directory).chain(self.markers.iter().map(|(file, _)| file))
    }

    fn matches(&self, root: &Root, directory: &File) -> io::Result<()> {
        if self.proof != Proof::read(root, directory, true)?
            || root
                .dir
                .identity
                .verify_sqlite_acl(directory.as_handle(), true)
                == self.change
        {
            return Err(unsafe_object());
        }
        if self.change {
            root.dir
                .identity
                .legacy_directory_acl(directory.as_handle())?;
        } else {
            root.verify()?;
        }
        Ok(())
    }

    pub(super) fn append(&self, snapshot: &mut Vec<u8>) {
        self.proof.append(snapshot);
        snapshot.push(self.markers.len() as u8);
        for (_, proof) in &self.markers {
            proof.append(snapshot);
        }
    }

    pub(super) fn recheck(&self, root: &Root) -> io::Result<()> {
        root.verify_container()?;
        self.matches(root, &self.directory)?;
        self.matches(root, &root.dir.handle)?;
        for (file, proof) in &self.markers {
            if *proof != Proof::read(root, file, false)? {
                return Err(unsafe_object());
            }
        }
        Ok(())
    }

    pub(super) fn acquire(&self, path: &Path, root: &Root) -> io::Result<Option<File>> {
        if !self.change {
            return Ok(None);
        }
        let writer = OpenOptions::new()
            .access_mode(ACL_ACCESS)
            .share_mode(SHARE_READ)
            .custom_flags(DIRECTORY_HANDLE_FLAGS)
            .open(path)?;
        self.matches(root, &writer)?;
        Ok(Some(writer))
    }

    pub(super) fn apply(&mut self, root: &mut Root, writer: Option<&File>) -> io::Result<()> {
        self.recheck(root)?;
        if self.change != writer.is_some() {
            return Err(unsafe_object());
        }
        if let Some(writer) = writer {
            let sd = Descriptor::from_sddl(&root.dir.identity.sqlite_directory_sddl())?;
            self.matches(root, writer)?;
            apply_dacl(writer, &sd)?;
            root.dir.protected = true;
            let fresh = Proof::read(root, &self.directory, true)?;
            if !self.proof.same_object(&fresh)
                || !root
                    .dir
                    .identity
                    .exact_sqlite_directory(self.directory.as_handle())
            {
                return Err(unsafe_object());
            }
            self.proof = fresh;
            self.change = false;
            self.matches(root, writer)?;
        }
        self.recheck(root)
    }
}
