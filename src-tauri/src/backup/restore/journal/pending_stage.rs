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
        || exists(&pending),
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
    handoff.finish_cleanup(|id,cleared,proof|{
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
    }).map_err(|_| "The committed restore could not finish the verified staging cleanup. Leave the journal and remaining files intact.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r911_group_refusal_only_points_to_a_fresh_offline_preview_with_all_original_records() {
        let message = check(
            true,
            true,
            || Ok(false),
            || Ok(true),
            || Err("case-secret".into()),
        )
        .unwrap_err();
        for expected in [
            "--staged-group <primary> <id>",
            "--staged-files <original-count>",
            "--cleared 0",
            "--cleared 1",
            "Notes alone was removed first",
            "independent --tail-sha256",
            "both original records",
            "Review every member again",
            "unknown or writable",
        ] {
            assert!(message.contains(expected), "{expected}");
        }
        for hidden in [
            "case-secret",
            "--protect-",
            "--confirm-review",
            "--verified-all-members",
        ] {
            assert!(!message.contains(hidden));
        }
        assert_eq!(
            check(true, true, || Ok(false), || Ok(true), || Ok(())),
            Ok(())
        );
    }

    #[test]
    fn r816_stage_tail_receipts_are_fixed_distinct_and_never_selectable_as_backups() {
        let id = "1aa8a656-42f7-4cd1-bfff-175efe93ad05";
        let value = [19u8; 32];
        let full = receipt(id, value).unwrap();
        for n in [1, 2] {
            let (name, contents) = tail_record(id, n, value).unwrap();
            assert_eq!(name, format!("agent-stage-tail-{id}-{n}.sha256"));
            assert_ne!(name, full.0);
            assert_eq!(contents, full.1);
            assert!(name.ends_with(".sha256"));
        }
        for n in [0, 3, usize::MAX] {
            assert!(tail_record(id, n, value).is_none());
        }
        assert!(tail_record(id, 1, [0; 32]).is_none());
        for other in [id.to_uppercase(), format!("../{id}"), format!("{id}-1")] {
            assert!(tail_record(&other, 1, value).is_none());
        }
        for marker in [
            "--staged-tail",
            "--tail-sha256",
            "--cleared",
            "two independently",
        ] {
            assert!(BLOCKED.contains(marker));
        }
    }

    #[test]
    fn r1051_any_shared_agent_copy_stops_the_restart_before_rewriting_the_source_record() {
        let mut seen = Vec::new();
        check_family(|name| {
            seen.push(name.to_owned());
            Ok(false)
        })
        .unwrap();
        assert_eq!(seen.len(), 4);
        for member in [
            "orchestration.db",
            "orchestration.db-wal",
            "orchestration.db-shm",
            "orchestration.db-journal",
        ] {
            let denied = check(
                true,
                true,
                || Ok(false),
                || Ok(true),
                || {
                    check_family(|name| {
                        if name == member {
                            Err("sensitive source".into())
                        } else {
                            Ok(true)
                        }
                    })
                },
            )
            .unwrap_err();
            for text in [
                "--staged-copies <id>",
                "--cleared <count>",
                "--staged-files <original-count>",
                "--tail-sha256",
                "--commit-sha256",
                "--stage-sha256",
            ] {
                assert!(denied.contains(text));
            }
            for text in [
                "sensitive source",
                "--protect-staged-copy",
                "--confirm-review",
                "--family ",
                "S-1-",
            ] {
                assert!(!denied.contains(text));
            }
        }
    }

    #[test]
    fn r756_restart_before_generation_only_checks_missing_instruction_committed_agent_residues() {
        for (commit, agent, instruction, pending) in [
            (false, true, false, true),
            (true, false, false, true),
            (true, true, true, true),
            (true, true, false, false),
        ] {
            check(
                commit,
                agent,
                || Ok(instruction),
                || Ok(pending),
                || panic!("unexpected inspection"),
            )
            .unwrap();
        }
        let fail = || Err("private marker".into());
        let denied = check(true, true, || Ok(false), || Ok(true), fail).unwrap_err();
        assert!(denied.contains("--agent-staged-remainder"));
        assert!(!denied.contains("private marker"));
        assert!(check(true, true, || Err("unknown".into()), || Ok(true), || Ok(())).is_err());
        assert!(
            check(
                true,
                true,
                || Ok(false),
                || Err("unknown".into()),
                || Ok(())
            )
            .is_err()
        );
        check(true, true, || Ok(false), || Ok(true), || Ok(())).unwrap();
    }

    #[test]
    fn r786_pending_startup_only_points_to_offline_previews_for_the_two_original_companions() {
        let refused = check(
            true,
            true,
            || Ok(false),
            || Ok(true),
            || Err("private path".into()),
        )
        .unwrap_err();
        for command in [
            "--agent-staged-remainder",
            "--companion-staged-remainder taomni.db",
            "--companion-staged-remainder notes.db",
            "--verified-independent-record",
            "--commit-sha256",
            "--stage-sha256",
            "All other files must be private",
        ] {
            assert!(refused.contains(command), "{command}");
        }
        for blocked in [
            "protect-staged",
            "--confirm-review",
            "--force",
            "private path",
            "vault.db",
            "taomni.db-wal",
        ] {
            assert!(!refused.contains(blocked), "{blocked}");
        }
    }

    #[test]
    fn r786_pending_startup_keeps_the_ordinary_private_restart_and_fails_before_touching_unauthorized_staging()
     {
        use std::cell::Cell;
        let observed = Cell::new(0);
        let inspect = || {
            observed.set(observed.get() + 1);
            Ok(())
        };
        check(true, true, || Ok(false), || Ok(true), inspect).unwrap();
        assert_eq!(observed.get(), 1);
        for (committed, agent, intent, pending) in [
            (true, true, true, true),
            (false, true, false, true),
            (true, false, false, true),
            (true, true, false, false),
        ] {
            check(committed, agent, || Ok(intent), || Ok(pending), inspect).unwrap();
        }
        assert!(check(true, true, || Ok(false), || Err("missing".into()), inspect).is_err());
        assert_eq!(observed.get(), 1);
    }

    #[test]
    fn r756_stage_record_is_opaque_and_distinct_from_the_committed_journal_and_backup_archives() {
        let id = "37c1b8e0-b6b6-4810-8e0a-53cf796dc1ea";
        let (name, text) = receipt(id, [15; 32]).unwrap();
        assert_eq!(name, format!("agent-stage-{id}.sha256"));
        assert_ne!(name, format!("agent-commit-{id}.sha256"));
        assert_eq!(text, "0f".repeat(32) + "\n");
        assert_eq!(text.len(), 65);
        for value in [id, ".db", "pending", "path", "generation", "user"] {
            assert!(!text.contains(value));
        }
        for bad in [
            "",
            "../backup",
            "37c1b8e0-b6b6-1810-8e0a-53cf796dc1ea",
            &id.to_ascii_uppercase(),
        ] {
            assert!(receipt(bad, [1; 32]).is_none());
        }
        assert!(receipt(id, [0; 32]).is_none());
    }
}
