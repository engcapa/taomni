//! Late startup guard and optional direct-restore receipts. Only the
//! already authorized cleanup can issue a prefix witness. No permission
//! change, restore retry or reconstructed partial state is allowed here.
#[cfg(windows)]
use super::*;
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::{pending_agent_restore, write_private_atomic};

const BLOCKED: &str = concat!(
    "Cannot verify the remaining staged Agent files. The original instruction is absent. ",
    "Keep the committed restore journal, private copies and complete staging directory. ",
    "Close every Taomni instance. Only with two independently preserved original records, run ",
    "taomni-cli orchestration profile-privacy --agent-staged-remainder --commit-sha256 <original> ",
    "--stage-sha256 <paired> --verified-independent-record --profile-dir \"<absolute-path>\" --json. ",
    "For one original staged session or notes database, replace only --agent-staged-remainder with ",
    "--companion-staged-remainder taomni.db or --companion-staged-remainder notes.db. ",
    "Select only the primary identified by both original records. All other files must be private. ",
    "If part of the staging group has already been removed, both records alone are insufficient. ",
    "Only with an independently kept matching agent-stage-tail record use --staged-tail ",
    "orchestration.db or --staged-tail taomni.db with the exact --cleared count and --tail-sha256. ",
    "When two or three staged primaries remain and several have read-only sharing, ",
    "preview --staged-group <primary> <id> with --staged-files <original-count> --cleared 0 ",
    "and both original records. Use --cleared 1 only if Notes alone was removed first, with ",
    "the matching independent --tail-sha256. Review every member again before each single change. ",
    "Before any staged or numbered review, inspect shared previous or rolling Agent files using ",
    "--staged-copies <id> --staged-files <original-count> --cleared <count> with the same ",
    "independent records and the exact tail proof after any removal. ",
    "Never use a current file as its own proof. Stop if any history is unknown or writable."
);

const CLOSED: &str = concat!(
    "Cannot verify the previous or rolling Agent files after staging cleanup. ",
    "Preserve the original committed journal and all backups. Close every Taomni instance. ",
    "Only with all three independently retained records from the original restore, preview ",
    "taomni-cli orchestration profile-privacy --closed-copies <id> --staged-files <original-count> ",
    "--commit-sha256 <original> --stage-sha256 <paired> --cleanup-sha256 <completed> ",
    "--verified-independent-record --profile-dir \"<absolute-path>\" --json. ",
    "Do not substitute a prefix, the surviving journal or a new restore. Stop on unknown or writable history."
);

fn location(
    pending: Result<bool, String>,
    copies: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    if pending? {
        return Ok(true);
    }
    copies().map_err(|_| CLOSED.to_owned())?;
    Ok(false)
}

fn check(
    committed: bool,
    agent: bool,
    instruction: impl FnOnce() -> Result<bool, String>,
    staging: impl FnOnce() -> Result<bool, String>,
    private: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !committed || !agent || instruction()? || !staging()? {
        return Ok(());
    }
    private().map_err(|_| BLOCKED.to_owned())
}

#[cfg(windows)]
fn exists(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(v) if !crate::plugin::data_contract::is_link(&v) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(BLOCKED.into()),
    }
}

// Only the Agent members are in the offline copy scope. Check all
// existing files before recovery can rewrite the original journal.
// Missing members do not grant authority to create or replace them.
fn check_family(mut present: impl FnMut(&str) -> Result<bool, String>) -> Result<(), String> {
    for name in crate::orchestration::store::snapshot::MEMBERS {
        present(name)?;
    }
    Ok(())
}

#[cfg(windows)]
fn check_copies(root: &Path, journal: &RestoreJournal) -> Result<(), String> {
    let saved = journal.agent_copies.as_ref().ok_or(BLOCKED)?.safety(root)?;
    let archive = saved.join("previous-agent");
    let rolling = root.join("backups/pre_restore_safety_copy");
    for path in [archive, rolling] {
        if exists(&path)? {
            no_symlink_ancestors(&path)?;
            let folder = Directory::open(&path)?;
            check_family(|name| folder.member(&path.join(name)))?;
            folder.verify()?;
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn preflight(root: &Path, journal: &RestoreJournal) -> Result<(), String> {
    let pending = root.join(PENDING_RESTORE_DIR);
    check(
        journal.committed,
        journal.agent_copies.is_some(),
        || exists(&root.join(RESTORE_INTENT_FILE)),
        || location(exists(&pending), || check_copies(root, journal)),
        || {
            // The original restart path may already have removed some
            // private files. Missing files confer no new offline authority.
            // Never require a new receipt for a private legacy restart.
            check_copies(root, journal)?;
            no_symlink_ancestors(&pending)?;
            let original = Directory::open(&pending)?;
            let folder = pending.join("databases");
            if exists(&folder)? {
                let databases = Directory::open(&folder)?;
                for name in MEMBERS {
                    databases.member(&folder.join(name))?;
                }
                for main in ["taomni.db", "notes.db"] {
                    for suffix in ["", "-wal", "-shm", "-journal"] {
                        databases.member(&folder.join(format!("{main}{suffix}")))?;
                    }
                }
                databases.verify()?;
            }
            original.verify()
        },
    )
}

#[cfg(windows)]
pub(super) fn prepare(
    profile: &Path,
    intent: &RestoreIntent,
) -> Option<pending_agent_restore::Prepared> {
    if intent.resumed_staging.is_some()
        || !intent.manifest.plugin_datasets.is_empty()
        || !(1..=3).contains(&intent.manifest.files.len())
    {
        return None;
    }
    let original = zeroize::Zeroizing::new(serde_json::to_vec_pretty(intent).ok()?);
    pending_agent_restore::prepare(profile, &original).ok()
}

fn receipt(id: &str, digest: [u8; 32]) -> Option<(String, String)> {
    let uuid = uuid::Uuid::parse_str(id).ok()?;
    if uuid.get_version_num() != 4
        || uuid.get_variant() != uuid::Variant::RFC4122
        || uuid.to_string() != id
        || digest == [0; 32]
    {
        return None;
    }
    Some((
        format!("agent-stage-{id}.sha256"),
        format!("{}\n", hex::encode(digest)),
    ))
}

fn cleanup_record(id: &str, digest: [u8; 32]) -> Option<(String, String)> {
    let (_, value) = receipt(id, digest)?;
    Some((format!("agent-cleanup-{id}.sha256"), value))
}

fn tail_record(id: &str, cleared: usize, digest: [u8; 32]) -> Option<(String, String)> {
    let (_, value) = receipt(id, digest)?;
    (1..=2)
        .contains(&cleared)
        .then(|| (format!("agent-stage-tail-{id}-{cleared}.sha256"), value))
}

#[cfg(windows)]
fn store(profile: &Path, record: Option<(String, String)>) -> Option<()> {
    let (name, value) = record?;
    let base = profile.join("backups");
    let root = Directory::open(&base).ok()?;
    let path = base.join(name);
    if root.member(&path).ok()? {
        return None;
    }
    write_private_atomic(&path, value.as_bytes(), false).ok()?;
    root.member(&path).ok()?.then_some(())
}

#[cfg(windows)]
pub(super) fn preserve(
    profile: &Path,
    journal: &RestoreJournal,
    prepared: pending_agent_restore::Prepared,
) -> Option<pending_agent_restore::Direct> {
    let persist = || -> Option<Option<pending_agent_restore::Direct>> {
        if !journal.committed || !journal.plugin_owners.is_empty() {
            return None;
        }
        let raw = zeroize::Zeroizing::new(serde_json::to_vec_pretty(journal).ok()?);
        let (id, proof, handoff) = prepared.finish_direct(profile, &raw).ok()?;
        store(profile, receipt(&id, proof))?;
        Some(handoff)
    };
    match persist() {
        Some(handoff) => handoff,
        None => {
            tracing::warn!(target:"backup","Optional Agent staging record unavailable. Restore cleanup continues.");
            None
        }
    }
}

#[cfg(all(windows, test))]
std::thread_local! {
    pub(super) static COLLIDE_PREFIX:std::cell::Cell<bool>=const { std::cell::Cell::new(false) };
    pub(super) static STOP_AFTER_PREFIX:std::cell::Cell<usize>=const { std::cell::Cell::new(0) };
}

#[cfg(windows)]
pub(super) fn clear_original(
    profile: &Path,
    handoff: pending_agent_restore::Direct,
) -> Result<(), String> {
    let (id,proof)=handoff.finish_recorded(|id,cleared,proof|{
        #[cfg(test)]
        if COLLIDE_PREFIX.with(|flag|flag.replace(false)){
            let (name,_)=tail_record(id,cleared,proof).unwrap();
            write_private_atomic(&profile.join("backups").join(name),b"existing",false)?;
        }
        if store(profile,tail_record(id,cleared,proof)).is_none(){
            tracing::warn!(target:"backup","Optional stage prefix record unavailable. No offline permission was granted.");
        }
        #[cfg(test)]
        if STOP_AFTER_PREFIX.with(|slot|{
            if slot.get()==cleared {slot.set(0);true}else{false}
        }){
            return Err(std::io::Error::other("Hosted stop after the selected stage prefix"));
        }
        Ok(())
    }).map_err(|_| "The committed restore could not finish the verified staging cleanup. Leave the journal and remaining files intact.".to_owned())?;
    if store(profile, cleanup_record(&id, proof)).is_none() {
        tracing::warn!(target:"backup","Optional cleanup record unavailable. No offline copy approval was granted.");
    }
    Ok(())
}

#[cfg(test)]
#[path = "pending_stage_tests.rs"]
mod tests;
