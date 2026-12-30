//! Late startup guard and optional original-record publication. No
//! automatic permission changes, no staging cleanup and no restore retry.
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

#[cfg(windows)]
pub(super) fn preserve(
    profile: &Path,
    journal: &RestoreJournal,
    prepared: pending_agent_restore::Prepared,
) {
    let persist = || -> Option<()> {
        if !journal.committed || !journal.plugin_owners.is_empty() {
            return None;
        }
        let raw = zeroize::Zeroizing::new(serde_json::to_vec_pretty(journal).ok()?);
        let (id, proof) = prepared.finish(profile, &raw).ok()?;
        let (name, value) = receipt(&id, proof)?;
        let base = profile.join("backups");
        let root = Directory::open(&base).ok()?;
        let path = base.join(name);
        if root.member(&path).ok()? {
            return None;
        }
        write_private_atomic(&path, value.as_bytes(), false).ok()?;
        root.member(&path).ok()?.then_some(())
    };
    if persist().is_none() {
        tracing::warn!(target:"backup","Optional Agent staging record unavailable. Restore cleanup continues.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
