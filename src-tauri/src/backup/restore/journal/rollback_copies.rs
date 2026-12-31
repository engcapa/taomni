//! Check every saved input before rebinding a generation. Recovery keeps a
//! small observation per row and never pins a full mailbox worth of handles.
use super::{
    RestoreJournal, RollbackEntry, agent, no_symlink_ancestors,
    rollback_layout::{INVALID, Layout},
    source::{self, Stamp},
};
use std::{fs, path::Path};

const CHANGED: &str = concat!(
    "Cannot verify a saved restore copy. Keep the original journal, staging, active files and backups. ",
    "Check the original positions and digests. Stop on a missing, replaced, busy or non-private source. ",
    "Never rebuild missing evidence from the current data."
);

pub(super) struct SavedSet {
    layout: Layout,
    copies: Vec<Option<Stamp>>,
}

impl SavedSet {
    pub(super) fn capture(
        root: &Path,
        journal: &RestoreJournal,
        layout: Layout,
    ) -> Result<Self, String> {
        layout.verify_positions(&journal.entries)?;
        let copies = journal
            .entries
            .iter()
            .map(|entry| {
                if !entry.existed {
                    return Ok(None);
                }
                if agent::member(root, &entry.path) {
                    agent::verify_saved(&entry.saved).map_err(|_| CHANGED)?;
                }
                let observed = Stamp::capture(&entry.saved).map_err(|_| CHANGED)?;
                if entry
                    .saved_sha256
                    .as_ref()
                    .is_some_and(|expected| *expected != observed.hash())
                {
                    return Err(CHANGED.to_string());
                }
                Ok(Some(observed))
            })
            .collect::<Result<_, String>>()?;
        // The callers recheck the original names and identities after
        // streaming the set, immediately before any state-changing step.
        Ok(Self { layout, copies })
    }

    pub(super) fn check(&self, rows: &[RollbackEntry]) -> Result<(), String> {
        if self.copies.len() != rows.len() {
            return Err(INVALID.into());
        }
        self.layout.verify_positions(rows)?;
        for (source, entry) in self.copies.iter().zip(rows) {
            no_symlink_ancestors(&entry.path).map_err(|_| INVALID)?;
            if let Some(stamp) = source {
                if !entry.existed {
                    return Err(INVALID.into());
                }
                let _held = stamp.reopen(&entry.saved).map_err(|_| CHANGED)?;
            } else if entry.existed
                || (matches!(self.layout, Layout::Numbered(_)) && source::present(&entry.saved)?)
            {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }

    pub(super) fn restore(
        &self,
        root: &Path,
        index: usize,
        entry: &RollbackEntry,
    ) -> Result<(), String> {
        let stamp = self
            .copies
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(INVALID)?;
        let input = stamp.reopen(&entry.saved).map_err(|_| CHANGED)?;
        if agent::member(root, &entry.path) {
            agent::publish(
                &entry.saved,
                &entry.path,
                Some(&stamp.hash()),
                Some(stamp.len()),
                false,
            )?;
            stamp
                .verify_held(&entry.saved, &input)
                .map_err(|_| CHANGED)?;
        } else {
            no_symlink_ancestors(&entry.path).map_err(|_| INVALID)?;
            let folder = entry.path.parent().ok_or(INVALID)?;
            fs::create_dir_all(folder).map_err(|_| CHANGED)?;
            let mut tmp = tempfile::NamedTempFile::new_in(folder).map_err(|_| CHANGED)?;
            stamp
                .copy_to(&entry.saved, &input, tmp.as_file_mut())
                .map_err(|_| CHANGED)?;
            tmp.as_file().sync_all().map_err(|_| CHANGED)?;
            stamp
                .verify_held(&entry.saved, &input)
                .map_err(|_| CHANGED)?;
            // Never replace data that appeared after the rollback's purge.
            tmp.persist_noclobber(&entry.path).map_err(|_| CHANGED)?;
        }
        Ok(())
    }
}
