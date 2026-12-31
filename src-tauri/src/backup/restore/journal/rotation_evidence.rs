//! Committed Agent rotation. Observe without writing, then advance only the verified slots.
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
    moves: Vec<usize>,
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
            moves: Vec::new(),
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
                receipt.moves.push(i);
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

    pub(super) fn before_cleanup(&self) -> Result<()> {
        if !self.complete || self.previous.is_none() || !self.moves.is_empty() {
            return Err(STOP.into());
        }
        self.check()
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

    // Only the names changed by this operation may acquire new stamps.
    // Recheck unrelated members and empty slots before each next write.
    pub(in super::super) fn finish(
        mut self,
        root: &Path,
        journal: &RestoreJournal,
        controls: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        #[cfg(all(windows, test))]
        if super::INTERRUPT_ONCE.with(|stop| stop.replace(false)) {
            return Err(super::ERROR.into());
        }
        self.advance(controls).map_err(|_| STOP)?;
        self.check_published(root, journal)?;
        #[cfg(all(windows, test))]
        if super::INTERRUPT_AFTER_PUBLISH.with(|stop| stop.replace(false)) {
            return Err(super::ERROR.into());
        }
        Ok(self)
    }

    // The writer must close before a Windows read-only Stamp can open.
    // Bridge that interval with a second, read-only handle. Check the
    // installed name against the writer before releasing it.
    pub(in super::super) fn published_file(
        path: &Path,
        writer: std::fs::File,
    ) -> Result<same_file::Handle> {
        let original = same_file::Handle::from_file(writer).map_err(|_| STOP)?;
        let file = crate::plugin::data_contract::open_regular(path).map_err(|_| STOP)?;
        let named = same_file::Handle::from_file(file).map_err(|_| STOP)?;
        if original != named {
            return Err(STOP.into());
        }
        Ok(named)
    }

    fn advance(&mut self, mut controls: impl FnMut() -> Result<()>) -> Result<()> {
        controls()?;
        self.verify()?;
        if self.previous.is_none() {
            self.safety.verify()?;
            self.previous = Some(Directory::create(&self.archive)?);
            self.retired = MEMBERS
                .iter()
                .map(|name| Slot {
                    path: self.archive.join(name),
                    original: None,
                })
                .collect();
        }
        // Primary first. An equal digest at the destination cannot prove a
        // rename, so compare open file identities as well as saved bytes.
        for &i in &self.moves {
            controls()?;
            self.verify()?;
            let current = &self.active[i];
            let retired = &self.retired[i];
            let original = current.original.as_ref().ok_or(STOP)?;
            let identity = original.for_rename(&current.path)?;
            crate::filebrowser::local_ops::rename_no_replace(&current.path, &retired.path)
                .map_err(|_| STOP)?;
            let moved = Slot::observe(self.previous.as_ref().ok_or(STOP)?, retired.path.clone())?;
            let witness = moved.original.as_ref().ok_or(STOP)?;
            if witness.hash() != original.hash()
                || same_file::Handle::from_file(witness.reopen(&moved.path)?).map_err(|_| STOP)?
                    != identity
            {
                return Err(STOP.into());
            }
            self.retired[i] = moved;
            self.active[i].original = None;
            #[cfg(all(windows, test))]
            if super::INTERRUPT_AFTER_MOVE.with(|stop| stop.replace(false)) {
                return Err(super::ERROR.into());
            }
        }
        self.moves.clear();
        // Sidecars first, primary last. Never accept a newly occupied
        // destination in place of a publication we have yet to perform.
        for i in (0..self.saved.len()).rev() {
            if self.active[i].original.is_some() || self.saved[i].original.is_none() {
                continue;
            }
            controls()?;
            self.verify()?;
            let source = &self.saved[i];
            let original = source.original.as_ref().ok_or(STOP)?;
            let _held = original.reopen(&source.path)?;
            let path = self.active[i].path.clone();
            let (_, identity) = super::agent::publish_checked(
                &source.path,
                &path,
                Some(&original.hash()),
                Some(original.len()),
                false,
                |file| Self::published_file(&path, file),
            )?;
            let published = Slot::observe(&self.rolling, path)?;
            let witness = published.original.as_ref().ok_or(STOP)?;
            if published.hash() != source.hash()
                || same_file::Handle::from_file(witness.reopen(&published.path)?)
                    .map_err(|_| STOP)?
                    != identity
            {
                return Err(STOP.into());
            }
            self.active[i] = published;
        }
        controls()?;
        self.verify()?;
        self.rolling.family(true)?;
        self.complete = true;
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
        if self.complete {
            self.check()?;
        } else {
            for slot in &self.saved {
                slot.check(&self.safety).map_err(|_| STOP)?;
            }
            if let Some(previous) = &self.previous {
                for slot in &self.retired {
                    if slot.original.is_some() {
                        slot.check(previous).map_err(|_| STOP)?;
                    }
                }
            }
            for (index, slot) in self.active.iter().enumerate() {
                if slot.original.is_some() && !self.moves.contains(&index) {
                    slot.check(&self.rolling).map_err(|_| STOP)?;
                }
            }
        }
        finished.check()
    }
}
