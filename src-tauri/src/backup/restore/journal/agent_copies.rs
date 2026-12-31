//! The rolling compatibility backup must represent one SQLite generation.
//! Preserve the prior family in a sibling of the journal's numbered copies.
//! A committed journal can resume after any individual rename or copy.
use super::{
    Directory, MEMBERS, RestoreJournal, RollbackEntry, agent, file_sha256, no_symlink_ancestors,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
#[path = "commit_record.rs"]
mod commit_record;

#[cfg(windows)]
pub(super) fn save_commit_record(
    root: &Path,
    intent: &super::RestoreIntent,
    journal: &RestoreJournal,
) -> bool {
    commit_record::preserve(root, intent, journal)
}

#[path = "rotation_evidence.rs"]
mod rotation_evidence;
pub(super) use rotation_evidence::RotationEvidence;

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
    #[cfg(windows)]
    pub(super) fn previous_digests(&self) -> [Option<&str>; 4] {
        self.previous.each_ref().map(|digest| digest.as_deref())
    }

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

    pub(super) fn safety(&self, root: &Path) -> Result<PathBuf> {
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

// Keep the producer's move order separate from lexical rollback numbers.
// Recovering or diagnosing a partial set must resolve every role first.
fn ordered<'a>(
    root: &Path,
    safety: &Path,
    entries: &'a [RollbackEntry],
) -> Result<[&'a RollbackEntry; 4]> {
    let [primary, wal, shm, journal] = MEMBERS.map(|name| assignment(root, safety, entries, name));
    Ok([primary?, wal?, shm?, journal?])
}

#[cfg(any(windows, test))]
const BLOCKED: &str = concat!(
    "Cannot verify a numbered Agent recovery file. Keep the original journal, intent, backups and staging. ",
    "Close all Taomni instances. To check for eligible read sharing offline, run ",
    "taomni-cli orchestration profile-privacy --agent-journal-members --profile-dir \"<absolute-path>\" --json. ",
    "For an incomplete rotation use --agent-rotating-members. ",
    "If the entire Agent family was published and both original controls remain, ",
    "use --agent-published-members. If either control is missing, stop using these commands. ",
    "Only if the original committed journal remains and both the intent and staging are absent, ",
    "preserve independent evidence and use --agent-closed-members --commit-sha256 <trusted-digest>. ",
    "If prior or rolling Agent files also have read sharing, first inspect --closed-copies <id> ",
    "only with independently retained commit, stage and final cleanup records. ",
    "If the instruction is gone and staging remains, check both Agent backup families using ",
    "--staged-copies <id> with the same independent records and counts before numbered files. ",
    "After the previous and rolling Agent copies are private, check shared numbered Agent files. ",
    "Use --staged-ordinals <id> --staged-files <original-count> --cleared <count> only with ",
    "independently preserved --commit-sha256 and --stage-sha256 records. After any staged removal ",
    "also require --tail-sha256 for exactly that step. Keep every surviving file unchanged. ",
    "If the instruction is gone but the entire staged set remains, --agent-staged-remainder ",
    "can check only the staged Agent file, and only after all numbered files are private. ",
    "Never use the surviving journal itself as its own witness. ",
    "Never approve unknown or writable history."
);

#[cfg(any(windows, test))]
const ROLLBACK_BLOCKED: &str = concat!(
    "Cannot verify a numbered Agent rollback file. The original journal is uncommitted. ",
    "Keep the original instruction, journal, staging and every backup. Close all Taomni instances. ",
    "If the active or staged Agent files also have read sharing, first review --agent-uncommitted-inputs ",
    "with the original rolling Agent family, or --agent-first-inputs only with four originally and still ",
    "empty Agent positions in the intact rolling folder. ",
    "For a complete match with the original active files only, check ",
    "taomni-cli orchestration profile-privacy --agent-uncommitted-members --profile-dir \"<absolute-path>\" --json. ",
    "For active primaries matching a nonempty prefix of the staged manifest instead, check ",
    "taomni-cli orchestration profile-privacy --agent-replaced-members --profile-dir \"<absolute-path>\" --json. ",
    "Stop if any file is unexplained or any ownership or access history is uncertain."
);

// Newer journals use canonical numbered copies for rollback and rotation.
// Check readability before recover_restore can replace the original generation.
// The ordinary rollback must still allow a partially replaced active family.
// The separate offline ACL reviews verify different active layouts.
#[cfg(windows)]
pub(super) fn check_numbered_permissions(root: &Path, journal: &RestoreJournal) -> Result<()> {
    let Some(plan) = journal.agent_copies.as_ref() else {
        return Ok(());
    };
    let safety = plan.safety(root)?;
    let _parent = Directory::open(safety.parent().ok_or(ERROR)?)?;
    let saved = Directory::open(&safety)?;
    preflight(root, &safety, &journal.entries, journal.committed, |path| {
        saved.member(path)
    })
}

#[cfg(any(windows, test))]
fn preflight(
    root: &Path,
    safety: &Path,
    rows: &[RollbackEntry],
    committed: bool,
    mut present: impl FnMut(&Path) -> Result<bool>,
) -> Result<()> {
    for entry in ordered(root, safety, rows)? {
        match present(&entry.saved) {
            Ok(found) if found == entry.existed => {}
            Err(_) if entry.existed => {
                return Err(if committed { BLOCKED } else { ROLLBACK_BLOCKED }.into());
            }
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

// Preserve the producer's original filtering and ordinal order. On a
// committed restart this compatibility loop is skipped. The private review
// can only attest the visible prefix and never authorizes copying a file.
pub(super) fn desktop_copies<'a>(
    root: &'a Path,
    entries: &'a [RollbackEntry],
) -> impl Iterator<Item = (&'a Path, &'a std::ffi::OsStr)> + 'a {
    entries.iter().filter_map(move |entry| {
        if !entry.existed || entry.path.parent() != Some(root) || agent::member(root, &entry.path) {
            return None;
        }
        Some((entry.saved.as_path(), entry.path.file_name()?))
    })
}

// The hosted restart tests stop at the original commit or a single
// production boundary. No hook is present in shipping builds.
#[cfg(all(windows, test))]
std::thread_local! {
    pub(super) static INTERRUPT_UNCOMMITTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_FIRST_FILE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_AFTER_MOVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_AFTER_PUBLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_AFTER_INTENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_AFTER_CLEANUP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static INTERRUPT_AFTER_COMPATIBILITY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    let assignments = ordered(root, &safety, &journal.entries)?;
    let archive = safety.join("previous-agent");
    let previous = agent::private_child(&archive)?;
    let mut changes = Vec::new();
    // Verify the complete prior and new sets before moving the primary.
    for (n, entry) in assignments.into_iter().enumerate() {
        let name = MEMBERS[n];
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
            #[cfg(all(windows, test))]
            if INTERRUPT_AFTER_MOVE.with(|stop| stop.replace(false)) {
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
    #[cfg(all(windows, test))]
    if INTERRUPT_AFTER_PUBLISH.with(|stop| stop.replace(false)) {
        return Err(ERROR.into());
    }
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
    fn r961_numbered_recovery_names_only_the_separately_witnessed_staging_preview() {
        let rows = [
            row(MEMBERS[0], 0, true),
            row(MEMBERS[3], 1, false),
            row(MEMBERS[2], 2, false),
            row(MEMBERS[1], 3, false),
        ];
        let fail = |done| {
            preflight(Path::new("owner"), Path::new("copy"), &rows, done, |_| {
                Err("details".into())
            })
            .unwrap_err()
        };
        let message = fail(true);
        for value in [
            "--staged-ordinals <id>",
            "--staged-files <original-count>",
            "--cleared <count>",
            "--commit-sha256 and --stage-sha256",
            "--tail-sha256 for exactly that step",
        ] {
            assert!(message.contains(value));
            assert!(!fail(false).contains(value));
        }
        for value in [
            "details",
            "--protect-staged-ordinal",
            "--ordinal ",
            "--confirm-review",
            "--verified-all-members",
        ] {
            assert!(!message.contains(value));
        }
        assert!(message.contains("--agent-closed-members"));
        assert!(message.contains("--agent-staged-remainder"));
        assert!(message.contains("Never approve unknown or writable history"));
    }

    #[test]
    fn r681_startup_distinguishes_matching_and_replaced_offline_checks_without_authorizing_either()
    {
        let root = Path::new("owner");
        let safety = Path::new("copy");
        let rows = [
            row(MEMBERS[0], 0, true),
            row(MEMBERS[3], 1, false),
            row(MEMBERS[2], 2, false),
            row(MEMBERS[1], 3, false),
        ];
        let fail = |done| {
            preflight(root, safety, &rows, done, |_| Err("private details".into())).unwrap_err()
        };
        let message = fail(false);
        for mode in ["--agent-uncommitted-members", "--agent-replaced-members"] {
            assert!(message.contains(mode));
            assert!(!fail(true).contains(mode));
        }
        assert!(message.contains("nonempty prefix"));
        for secret in [
            "private details",
            "--confirm-review",
            "--ordinal",
            "--agent-replaced-member ",
            "--verified-read-only-history",
        ] {
            assert!(!message.contains(secret));
        }
        assert!(preflight(root, safety, &rows, false, |p| Ok(p == safety.join("0"))).is_ok());
    }

    #[test]
    fn r651_preflight_keeps_rollback_and_rotation_guidance_exclusive_and_resolves_every_role_first()
    {
        let root = Path::new("owner");
        let safety = Path::new("copy");
        let mut rows = [
            row("notes.db", 0, true),
            row("notes.db-journal", 1, false),
            row("notes.db-shm", 2, false),
            row("notes.db-wal", 3, false),
            row(MEMBERS[0], 4, true),
            row(MEMBERS[3], 5, false),
            row(MEMBERS[2], 6, false),
            row(MEMBERS[1], 7, true),
        ];
        for committed in [false, true] {
            let mut checked = Vec::new();
            preflight(root, safety, &rows, committed, |path| {
                checked.push(path.to_owned());
                Ok(path == safety.join("4") || path == safety.join("7"))
            })
            .unwrap();
            assert_eq!(checked, [4, 7, 6, 5].map(|n| safety.join(n.to_string())));
            let error =
                preflight(root, safety, &rows, committed, |_| Err("untrusted".into())).unwrap_err();
            assert_eq!(error.contains("--agent-uncommitted-members"), !committed);
            assert_eq!(error.contains("--agent-journal-members"), committed);
            assert!(!error.contains("untrusted"));
            assert!(preflight(root, safety, &rows, committed, |_| Ok(false)).is_err());
            assert!(preflight(root, safety, &rows, committed, |_| Ok(true)).is_err());
        }
        rows[5].saved = safety.join("05");
        assert!(
            preflight(root, safety, &rows, false, |_| panic!(
                "invalid absent role"
            ))
            .is_err()
        );
    }

    #[test]
    fn r626_final_publication_checks_only_existing_desktop_companions_in_original_ordinal_order() {
        let root = Path::new("owner");
        let backup = Path::new("copy");
        let rows = [
            row("notes.db", 0, true),
            row("notes.db-journal", 1, true),
            row("notes.db-shm", 2, false),
            row("notes.db-wal", 3, true),
            row(MEMBERS[0], 4, true),
            row(MEMBERS[3], 5, true),
            row(MEMBERS[2], 6, true),
            row(MEMBERS[1], 7, true),
            row("taomni.db", 8, true),
            row("taomni.db-journal", 9, false),
            row("taomni.db-shm", 10, true),
            row("taomni.db-wal", 11, false),
            row("mail-cache/account.db", 12, true),
        ];
        let desktop = desktop_copies(root, &rows)
            .map(|(path, name)| (path.to_owned(), name.to_str().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(
            desktop,
            [
                (backup.join("0"), "notes.db"),
                (backup.join("1"), "notes.db-journal"),
                (backup.join("3"), "notes.db-wal"),
                (backup.join("8"), "taomni.db"),
                (backup.join("10"), "taomni.db-shm")
            ]
        );
        let agent = ordered(root, backup, &rows).unwrap();
        let published = agent
            .into_iter()
            .rev()
            .map(|e| e.saved.clone())
            .collect::<Vec<_>>();
        assert_eq!(published, [5, 6, 7, 4].map(|n| backup.join(n.to_string())));
    }

    #[test]
    fn r596_production_order_moves_the_old_primary_first_and_publishes_the_new_primary_last() {
        let root = Path::new("owner");
        let saved = Path::new("copy");
        assert_eq!(
            MEMBERS,
            [
                "orchestration.db",
                "orchestration.db-wal",
                "orchestration.db-shm",
                "orchestration.db-journal"
            ]
        );
        let mut records = vec![
            row("notes.db", 0, true),
            row("notes.db-journal", 1, false),
            row("notes.db-shm", 2, false),
            row("notes.db-wal", 3, false),
            row(MEMBERS[0], 4, true),
            row(MEMBERS[3], 5, true),
            row(MEMBERS[2], 6, false),
            row(MEMBERS[1], 7, true),
        ];
        let roles = ordered(root, saved, &records).unwrap();
        assert_eq!(
            roles.map(|r| r.saved.clone()),
            [4, 7, 6, 5].map(|n| saved.join(n.to_string()))
        );
        let publish = roles
            .into_iter()
            .rev()
            .filter(|v| v.existed)
            .map(|v| v.path.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            publish,
            [MEMBERS[3], MEMBERS[1], MEMBERS[0]].map(|name| root.join(name))
        );
        records[6].saved = saved.join("06");
        assert!(
            ordered(root, saved, &records).is_err(),
            "an absent companion still owns its slot"
        );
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
