//! The rolling compatibility backup must represent one SQLite generation.
//! Preserve the prior family in a sibling of the journal's numbered copies.
//! A committed journal can resume after any individual rename or copy.
use super::{
    Directory, MEMBERS, RestoreJournal, RollbackEntry, agent, file_sha256, no_symlink_ancestors,
};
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

// Ordinals include every destination, including unused slots and other
// databases. Never infer an Agent role from a numeric basename.
fn assignment<'a>(
    root: &Path,
    safety: &Path,
    entries: &'a [RollbackEntry],
    name: &str,
) -> Result<&'a RollbackEntry> {
    if !MEMBERS.contains(&name) {
        return Err(ERROR.into());
    }
    let path = root.join(name);
    let mut candidates = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.path == path);
    let (ordinal, entry) = candidates.next().ok_or(ERROR)?;
    if candidates.next().is_some()
        || entry.path.as_os_str() != path.as_os_str()
        || entry.saved.as_os_str() != safety.join(ordinal.to_string()).as_os_str()
        || entry.existed != entry.saved_sha256.is_some()
    {
        return Err(ERROR.into());
    }
    Ok(entry)
}

#[cfg(windows)]
const BLOCKED: &str = concat!(
    "Cannot verify a numbered Agent recovery file. Keep the original journal, intent, backups and staging. ",
    "Close all Taomni instances. To check for eligible read sharing offline, run ",
    "taomni-cli orchestration profile-privacy --agent-journal-members --profile-dir \"<absolute-path>\" --json. ",
    "Never approve unknown or writable history."
);

// A blocked shared file must be detected before recover_restore can
// replace missing or mismatched generation evidence in the original
// journal. The actual rotation still verifies each digest before use.
#[cfg(windows)]
pub(super) fn check_committed_permissions(root: &Path, journal: &RestoreJournal) -> Result<()> {
    let Some(plan) = journal.agent_copies.as_ref().filter(|_| journal.committed) else {
        return Ok(());
    };
    let safety = plan.safety(root)?;
    let _parent = Directory::open(safety.parent().ok_or(ERROR)?)?;
    let saved = Directory::open(&safety)?;
    for name in MEMBERS {
        let entry = assignment(root, &safety, &journal.entries, name)?;
        match saved.member(&entry.saved) {
            Ok(found) if found == entry.existed => {}
            Err(_) if entry.existed => return Err(BLOCKED.into()),
            _ => return Err(ERROR.into()),
        }
    }
    Ok(())
}

fn saved_member(folder: &Directory, entry: &RollbackEntry) -> Result<Option<String>> {
    let result = digest(folder, &entry.saved);
    #[cfg(windows)]
    if result.is_err() && entry.existed {
        return Err(BLOCKED.into());
    }
    result
}

// The hosted restart test stops exactly between committing the original
// journal and touching any member. No hook is present in shipping builds.
#[cfg(all(windows, test))]
std::thread_local! {
    pub(super) static INTERRUPT_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn finish(root: &Path, journal: &RestoreJournal) -> Result<()> {
    let Some(plan) = journal.agent_copies.as_ref() else {
        return Ok(());
    };
    if !journal.committed {
        return Err(ERROR.into());
    }
    #[cfg(all(windows, test))]
    if INTERRUPT_ONCE.with(|stop| stop.replace(false)) {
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
        let entry = assignment(root, &safety, &journal.entries, name)?;
        if saved_member(&saved, entry)? != entry.saved_sha256 {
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

#[cfg(test)]
mod tests {
    use super::*;
    fn row(name: &str, ordinal: u32, exists: bool) -> RollbackEntry {
        RollbackEntry {
            path: Path::new("owner").join(name),
            saved: Path::new("copy").join(ordinal.to_string()),
            existed: exists,
            saved_sha256: exists.then(|| "0".repeat(64)),
        }
    }

    #[test]
    fn r566_committed_assignment_keeps_non_agent_and_absent_slots_in_the_original_order() {
        let entries = [
            row("notes.db", 0, true),
            row("notes.db-journal", 1, false),
            row(MEMBERS[0], 2, true),
            row(MEMBERS[3], 3, false),
            row(MEMBERS[1], 4, true),
        ];
        let find = |name: &str| assignment(Path::new("owner"), Path::new("copy"), &entries, name);
        assert_eq!(find(MEMBERS[1]).unwrap().saved, Path::new("copy").join("4"));
        assert!(!find(MEMBERS[3]).unwrap().existed);
        assert_eq!(find(MEMBERS[0]).unwrap().saved, Path::new("copy").join("2"));
        assert!(find(MEMBERS[2]).is_err());
        assert!(find("notes.db").is_err());
    }

    #[test]
    fn r566_committed_assignment_rejects_duplicate_alias_wrong_directory_and_incomplete_receipt() {
        let root = Path::new("owner");
        let saved = Path::new("copy");
        let name = MEMBERS[0];
        let refused =
            |rows: &[RollbackEntry]| assert!(assignment(root, saved, rows, name).is_err());
        refused(&[row(name, 0, true), row(name, 1, false)]);
        refused(&[row(name, 1, true)]);
        for other in [saved.join("00"), saved.join("./0"), root.join("0")] {
            let mut changed = row(name, 0, true);
            changed.saved = other;
            refused(&[changed]);
        }
        let mut altered = row(name, 0, true);
        altered.path = root.join(".").join(name);
        refused(&[altered]);
        for existed in [false, true] {
            let mut changed = row(name, 0, existed);
            changed.existed = !existed;
            refused(&[changed]);
        }
    }
}
