//! The Agent SQLite family shares its parent with the desktop stores. Prove
//! the selected directory is an offline Taomni profile, without opening any
//! database through SQLite, reading content or traversing its children.
use super::*;

pub(super) struct DirectoryReview {
    pub(super) change: bool,
    directory: File,
    markers: Vec<File>,
    evidence: Vec<u8>,
}

impl DirectoryReview {
    pub(super) fn pin(path: &Path, root: &Root) -> io::Result<Self> {
        if path.parent().and_then(Path::parent).is_none() {
            return Err(unsafe_object());
        }
        let directory = OpenOptions::new()
            .access_mode(READ | WRITE_DAC | 0x20)
            .share_mode(SHARE_READ)
            .custom_flags(DIRECTORY_HANDLE_FLAGS)
            .open(path)?;
        let change = !root
            .dir
            .identity
            .verify_sqlite_acl(directory.as_handle(), true);
        let mut markers = Vec::new();
        for name in ["taomni.db", "notes.db", "vault.db"] {
            // Sharing violations (including a live desktop writer), missing
            // markers and non-owner-controlled files are hard failures.
            let file = root.dir.open_child(name, READ, 0, OPEN, None)?;
            markers.push(file);
        }
        let mut result = Self {
            change,
            directory,
            markers,
            evidence: Vec::new(),
        };
        result.evidence = result.inspect(root)?;
        Ok(result)
    }

    fn inspect(&self, root: &Root) -> io::Result<Vec<u8>> {
        root.verify_container()?;
        let directory = file_info(&self.directory, true)?;
        let expected = file_info(&root.dir.handle, true)?;
        if directory.volume_serial_number != expected.volume_serial_number
            || directory.index_high != expected.index_high
            || directory.index_low != expected.index_low
            || root
                .dir
                .identity
                .verify_sqlite_acl(self.directory.as_handle(), true)
                == self.change
        {
            return Err(unsafe_object());
        }
        let mut evidence = vec![u8::from(self.change)];
        append_identity(&mut evidence, directory);
        if self.change {
            let acl = root
                .dir
                .identity
                .legacy_directory_acl(self.directory.as_handle())?;
            evidence.extend_from_slice(&(acl.len() as u64).to_le_bytes());
            evidence.extend_from_slice(&acl);
        } else {
            root.verify()?;
        }
        for marker in &self.markers {
            let info = file_info(marker, false)?;
            if !root
                .dir
                .identity
                .verify_trusted_container_acl(marker.as_handle())
            {
                return Err(unsafe_object());
            }
            append_identity(&mut evidence, info);
        }
        Ok(evidence)
    }

    pub(super) fn append(&self, snapshot: &mut Vec<u8>) {
        snapshot.extend_from_slice(b"taomni.desktop.directory.v1\0");
        snapshot.extend_from_slice(&(self.evidence.len() as u64).to_le_bytes());
        snapshot.extend_from_slice(&self.evidence);
    }

    pub(super) fn recheck(&self, root: &Root) -> io::Result<()> {
        if self.evidence != self.inspect(root)? {
            return Err(unsafe_object());
        }
        Ok(())
    }

    pub(super) fn apply(&self, root: &mut Root) -> io::Result<()> {
        self.recheck(root)?;
        if self.change {
            let sd = Descriptor::from_sddl(&root.dir.identity.sqlite_directory_sddl())?;
            apply_dacl(&self.directory, &sd)?;
            root.dir.protected = true;
        }
        root.verify()
    }
}
