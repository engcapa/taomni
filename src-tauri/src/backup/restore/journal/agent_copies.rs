//! The rolling compatibility backup must represent one SQLite generation.
//! Preserve the prior family in a sibling of the journal's numbered copies.
//! A committed journal can resume after any individual rename or copy.
use super::{Directory, MEMBERS, RestoreJournal, agent, file_sha256, no_symlink_ancestors};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const ERROR: &str = "Agent recovery set changed. Recovery files retained.";
type Result<T> = std::result::Result<T, String>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rotation {
    directory: String,
    previous: [Option<String>; 4],
}

fn digest(folder: &Directory, path: &Path) -> Result<Option<String>> {
    if !folder.member(path)? {
        return Ok(None);
    }
    let value = file_sha256(path).map_err(|_| ERROR)?;
    if !folder.member(path)? {
        return Err(ERROR.into());
    }
    Ok(Some(value))
}

impl Rotation {
    pub(super) fn capture(safety: &Path, legacy: &Path, folder: &Directory) -> Result<Self> {
        let directory = safety
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(ERROR)?
            .to_owned();
        let mut previous: [Option<String>; 4] = Default::default();
        for (i, name) in MEMBERS.iter().enumerate() {
            previous[i] = digest(folder, &legacy.join(name))?;
        }
        Ok(Self {
            directory,
            previous,
        })
    }

    fn safety(&self, root: &Path) -> Result<PathBuf> {
        let key = self.directory.strip_prefix("restore-").ok_or(ERROR)?;
        let uuid = uuid::Uuid::parse_str(key).map_err(|_| ERROR)?;
        if key != uuid.to_string() || uuid.get_version_num() != 4 {
            return Err(ERROR.into());
        }
        let safety = root.join("backups").join(&self.directory);
        no_symlink_ancestors(&safety)?;
        Ok(safety)
    }
}

pub(super) fn finish(root: &Path, journal: &RestoreJournal) -> Result<()> {
    let Some(plan) = journal.agent_copies.as_ref() else {
        return Ok(());
    };
    if !journal.committed {
        return Err(ERROR.into());
    }
    let safety = plan.safety(root)?;
    let _parent = Directory::open(safety.parent().ok_or(ERROR)?)?;
    let saved = Directory::open(&safety)?;
    let legacy = root.join("backups/pre_restore_safety_copy");
    no_symlink_ancestors(&legacy)?;
    let rolling = Directory::open(&legacy)?;
    let archive = safety.join("previous-agent");
    let previous = agent::private_child(&archive)?;
    let mut changes = Vec::new();
    // Verify the complete prior and new sets before moving the primary.
    for (n, name) in MEMBERS.iter().enumerate() {
        let mut candidates = journal
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.path == root.join(name));
        let (ordinal, entry) = candidates.next().ok_or(ERROR)?;
        if candidates.next().is_some()
            || entry.saved != safety.join(ordinal.to_string())
            || entry.existed != entry.saved_sha256.is_some()
            || digest(&saved, &entry.saved)? != entry.saved_sha256
        {
            return Err(ERROR.into());
        }
        let dest = legacy.join(name);
        let retired = archive.join(name);
        let old = digest(&previous, &retired)?;
        let current = digest(&rolling, &dest)?;
        let needs_move = plan.previous[n].is_some() && old.is_none();
        if needs_move {
            if current != plan.previous[n] {
                return Err(ERROR.into());
            }
        } else if old != plan.previous[n] || (current.is_some() && current != entry.saved_sha256) {
            return Err(ERROR.into());
        }
        changes.push((entry, dest, retired, needs_move, current));
    }
    // Remove the rolling primary first. A reader cannot open it against a
    // mixture of old and new journals. Nothing in the old set is deleted.
    for (_, src, dst, moving, expected) in &changes {
        if *moving {
            if digest(&rolling, src)? != *expected {
                return Err(ERROR.into());
            }
            crate::filebrowser::local_ops::rename_no_replace(src, dst).map_err(|_| ERROR)?;
            if digest(&previous, dst)? != *expected {
                return Err(ERROR.into());
            }
        }
    }
    // Sidecars first, primary last. An exact copy may already be present
    // from a previous restart. Never replace an unexpected file.
    for (entry, dest, _, _, _) in changes.iter().rev() {
        match digest(&rolling, dest)? {
            None if entry.existed => {
                agent::publish(
                    &entry.saved,
                    dest,
                    entry.saved_sha256.as_deref(),
                    None,
                    false,
                )?;
            }
            actual if actual == entry.saved_sha256 => {}
            _ => return Err(ERROR.into()),
        }
    }
    rolling.family(true)?;
    Ok(())
}
