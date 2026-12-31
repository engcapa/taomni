//! Read-only restart check for the committed Agent compatibility rotation.
//! An old set moves primary first. Only after the last move may the new
//! set appear, sidecars first. An interruption must match one such prefix.
use super::super::source::Stamp;
use super::{
    Directory, MEMBERS, Path, PathBuf, RestoreJournal, Result, no_symlink_ancestors, ordered,
};
use std::io::ErrorKind;

const STOP: &str = concat!(
    "Cannot verify the committed Agent rotation. Keep the original journal, ",
    "instruction, staging, numbered, previous and rolling copies. ",
    "Do not move files or reconstruct a missing primary."
);

struct Slot {
    path: PathBuf,
    original: Option<Stamp>,
}

impl Slot {
    fn observe(folder: &Directory, path: PathBuf) -> Result<Self> {
        let original = folder
            .member(&path)?
            .then(|| Stamp::capture(&path))
            .transpose()?;
        Ok(Self { path, original })
    }

    fn hash(&self) -> Option<String> {
        self.original.as_ref().map(Stamp::hash)
    }

    fn check(&self, folder: &Directory) -> Result<()> {
        if folder.member(&self.path)? != self.original.is_some() {
            return Err(STOP.into());
        }
        if let Some(stamp) = &self.original {
            stamp.reopen(&self.path)?;
        }
        Ok(())
    }
}

pub(in super::super) struct RotationEvidence {
    safety: Directory,
    rolling: Directory,
    archive: PathBuf,
    previous: Option<Directory>,
    saved: Vec<Slot>,
    active: Vec<Slot>,
    retired: Vec<Slot>,
    complete: bool,
}

fn absent(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() && !meta.is_symlink() => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        _ => Err(STOP.into()),
    }
}

impl RotationEvidence {
    pub(in super::super) fn capture(root: &Path, journal: &RestoreJournal) -> Result<Option<Self>> {
        if !journal.committed || journal.agent_copies.is_none() {
            return Ok(None);
        }
        Self::observe(root, journal)
            .map(Some)
            .map_err(|_| STOP.into())
    }

    fn observe(root: &Path, journal: &RestoreJournal) -> Result<Self> {
        let plan = journal.agent_copies.as_ref().ok_or(STOP)?;
        let safety = plan.safety(root)?;
        let _parent = Directory::open(safety.parent().ok_or(STOP)?)?;
        let legacy = root.join("backups/pre_restore_safety_copy");
        no_symlink_ancestors(&legacy)?;
        let entries = ordered(root, &safety, &journal.entries)?;
        let archive = safety.join("previous-agent");
        let previous = if absent(&archive)? {
            None
        } else {
            no_symlink_ancestors(&archive)?;
            Some(Directory::open(&archive)?)
        };
        let mut receipt = Self {
            safety: Directory::open(&safety)?,
            rolling: Directory::open(&legacy)?,
            archive,
            previous,
            saved: Vec::new(),
            active: Vec::new(),
            retired: Vec::new(),
            complete: false,
        };
        // The producer never captures an orphaned original family.
        if (plan.previous[0].is_none() && plan.previous.iter().any(Option::is_some))
            || (!entries[0].existed && entries.iter().any(|entry| entry.existed))
        {
            return Err(STOP.into());
        }
        let mut pending_move = false;
        let mut published = false;
        let mut pending_copy = false;
        for (i, entry) in entries.into_iter().enumerate() {
            let name = MEMBERS[i];
            let numbered = Slot::observe(&receipt.safety, entry.saved.clone())?;
            if numbered.hash() != entry.saved_sha256 {
                return Err(STOP.into());
            }
            receipt.saved.push(numbered);
            let current = Slot::observe(&receipt.rolling, legacy.join(name))?;
            let live = current.hash();
            receipt.active.push(current);
            let retired = if let Some(folder) = &receipt.previous {
                let old = Slot::observe(folder, receipt.archive.join(name))?;
                let hash = old.hash();
                receipt.retired.push(old);
                hash
            } else {
                None
            };
            let expected = &plan.previous[i];
            if expected.is_some() && retired.is_none() {
                if &live != expected {
                    return Err(STOP.into());
                }
                pending_move = true;
                continue;
            }
            if &retired != expected || (pending_move && retired.is_some()) {
                return Err(STOP.into());
            }
            // In primary-first traversal the published rows form a suffix
            // of the nonempty destinations, even across absent sidecars.
            if live.is_some() {
                if live != entry.saved_sha256 {
                    return Err(STOP.into());
                }
                published = true;
            } else if entry.existed {
                if published {
                    return Err(STOP.into());
                }
                pending_copy = true;
            }
        }
        if published && pending_move {
            return Err(STOP.into());
        }
        receipt.complete = !pending_move && !pending_copy;
        Ok(receipt)
    }

    pub(in super::super) fn check(&self) -> Result<()> {
        self.verify().map_err(|_| STOP.into())
    }

    fn verify(&self) -> Result<()> {
        for slot in &self.saved {
            slot.check(&self.safety)?;
        }
        for slot in &self.active {
            slot.check(&self.rolling)?;
        }
        if let Some(folder) = &self.previous {
            for slot in &self.retired {
                slot.check(folder)?;
            }
        } else if !absent(&self.archive)? {
            return Err(STOP.into());
        }
        Ok(())
    }

    pub(in super::super) fn check_published(
        &self,
        root: &Path,
        journal: &RestoreJournal,
    ) -> Result<()> {
        // The rolling and previous names intentionally change. The original
        // numbered sources must still be the same objects, including holes.
        let finished = Self::capture(root, journal)?.ok_or(STOP)?;
        if !finished.complete {
            return Err(STOP.into());
        }
        for slot in &self.saved {
            slot.check(&self.safety).map_err(|_| STOP)?;
        }
        finished.check()
    }
}
