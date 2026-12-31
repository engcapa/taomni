//! A restart holds the exclusive profile lease and cannot use the offline
//! approval API. Keep only fixed, already-private staging and rolling
//! objects pinned while the ordinary rollback inspects its saved data.
//! This guard cannot set a DACL, move an object or decide to roll back.
use super::*;
use crate::committed_journal::inputs::prior_layout;

struct Branch {
    parent: Option<Folder>,
    files: Option<Region>,
}

impl Branch {
    fn open(
        path: PathBuf,
        leaf: &str,
        names: impl IntoIterator<Item = &'static str>,
        volume: u32,
    ) -> io::Result<Self> {
        // Establish the parent pin before even probing the second name.
        let parent = present(&path)?
            .then(|| Folder::pin(&path, Role::Private, false))
            .transpose()?;
        let files = if parent.is_some() {
            let folder = path.join(leaf);
            if present(&folder)? {
                Some(Region::open(folder, names, volume)?)
            } else {
                None
            }
        } else {
            None
        };
        Ok(Self { parent, files })
    }

    fn record(
        &self,
        profile: &RollbackInputs,
        parent: &str,
        leaf: &str,
        bytes: &mut Vec<u8>,
    ) -> io::Result<()> {
        let path = profile.path.join(parent);
        if self.parent.is_some() != present(&path)? {
            return Err(unsafe_object());
        }
        bytes.push(u8::from(self.parent.is_some()));
        let Some(folder) = &self.parent else {
            return Ok(());
        };
        let owner = &profile.root.dir.identity;
        folder.verify(owner)?;
        same_volume(folder, parent, profile.volume)?;
        append_entry(bytes, parent, Some(&folder.proof));
        stamp(bytes, &folder.pin.dir.handle)?;
        if self.files.is_some() != present(&path.join(leaf))? {
            return Err(unsafe_object());
        }
        bytes.push(u8::from(self.files.is_some()));
        if let Some(region) = &self.files {
            region.folder.verify(owner)?;
            same_volume(&region.folder, leaf, profile.volume)?;
            append_entry(bytes, leaf, Some(&region.folder.proof));
            stamp(bytes, &region.folder.pin.dir.handle)?;
            guards::records(&region.folder.pin, &region.entries, profile.volume, bytes)?;
        }
        Ok(())
    }
}

/// A read-only guard for a Windows recovery that has not committed yet.
/// The caller owns the exclusive restore lease and the actual journal.
/// Unlike an offline consent, this supplies no authority to change files.
pub struct RollbackInputs {
    root: Root,
    path: PathBuf,
    volume: u32,
    staged: Branch,
    backups: Branch,
    snapshot: Vec<u8>,
}

impl RollbackInputs {
    pub fn pin(path: &Path, previous: [Option<&str>; 4]) -> io::Result<Self> {
        let root = Root::open(path, false)?;
        let volume = identified(&root.dir.handle, true)?.volume_serial_number;
        let staged = Branch::open(
            path.join(STAGED),
            DATABASES,
            MEMBERS.into_iter().chain(SESSION).chain(NOTES),
            volume,
        )?;
        let backups = Branch::open(path.join(BACKUPS), ROLLING, MEMBERS, volume)?;
        // Rotation::capture takes place only after the rolling directory
        // exists. An absent directory cannot prove four empty positions.
        let rolling = &backups.files.as_ref().ok_or_else(unsafe_object)?.entries;
        let observed = MEMBERS.map(|name| rolling[name].is_some());
        prior_layout(previous.map(|s| s.is_some()), observed).ok_or_else(unsafe_object)?;
        // Original restore journals predate the offline size budget.
        // Match each previously recorded member with a streaming digest
        // without imposing a new offline approval limit on old recovery.
        for (name, expected) in MEMBERS.into_iter().zip(previous) {
            if let Some(digest) = expected {
                let mut remaining = u64::MAX;
                verify_hash(item(rolling, name)?, digest, &mut remaining, false)?;
            }
        }
        let mut result = Self {
            root,
            path: path.to_owned(),
            volume,
            staged,
            backups,
            snapshot: vec![],
        };
        result.snapshot = result.record()?;
        result.verify()?;
        Ok(result)
    }

    // Journal and primary updates legitimately change profile timestamps.
    // Keep the actual profile handle and ACL, not that parent's timestamps.
    fn record(&self) -> io::Result<Vec<u8>> {
        self.root.verify()?;
        let owner = &self.root.dir.identity;
        if owner != &LogonIdentity::current()? {
            return Err(unsafe_object());
        }
        let mut bytes = owner.safety_evidence(self.root.dir.handle.as_handle())?;
        self.staged.record(self, STAGED, DATABASES, &mut bytes)?;
        self.backups.record(self, BACKUPS, ROLLING, &mut bytes)?;
        Ok(bytes)
    }

    pub fn verify(&self) -> io::Result<()> {
        if self.record()? != self.snapshot {
            return Err(unsafe_object());
        }
        Ok(())
    }

    /// Never clear a newly appeared path that was absent when recovery began.
    pub fn had_staging(&self) -> bool {
        self.staged.parent.is_some()
    }
}
