//! Restart-time atomic file application and compatible rollback journal.
mod agent_copies;
#[cfg(test)]
mod agent_tests;
mod committed_stage;
mod input_gate;
#[cfg(any(windows, test))]
mod pending_stage;
mod restart;
mod rollback_copies;
mod rollback_layout;
mod source;

use super::super::{legacy_browser, manifest::file_sha256, plugins};
use super::agent;
use super::paths::{destination, no_symlink_ancestors};
use super::{PENDING_RESTORE_DIR, RESTORE_INTENT_FILE, RestoreIntent};
use crate::orchestration::store::snapshot::{Directory, MEMBERS};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub(crate) const JOURNAL_FILE: &str = "restore_journal.json";

#[derive(Serialize, Deserialize)]
struct RollbackEntry {
    path: PathBuf,
    saved: PathBuf,
    existed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_sha256: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct RestoreJournal {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "committed_stage::read_objects"
    )]
    staged_objects_v1: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_copies: Option<agent_copies::Rotation>,
    entries: Vec<RollbackEntry>,
    committed: bool,
    #[serde(default)]
    plugin_owners: Vec<String>,
    #[serde(default)]
    profile_generation: Option<taomni_plugin_api::services::ProfileGeneration>,
}

fn replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    no_symlink_ancestors(dst)?;
    let parent = dst.parent().ok_or("Invalid restore destination")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    std::fs::copy(src, tmp.path()).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(dst).map_err(|e| e.error.to_string())?;
    Ok(())
}
fn recovery_root(app_data: &Path, journal: &RestoreJournal) -> Result<Option<Directory>, String> {
    let members: Vec<_> = journal
        .entries
        .iter()
        .filter(|entry| agent::member(app_data, &entry.path))
        .collect();
    if members.is_empty() {
        return Ok(None);
    }
    no_symlink_ancestors(app_data)?;
    let guard = Directory::open(app_data)?;
    // Mid-restore, even the primary may be between names. Never silently
    // combine sidecars absent from a legacy journal with a new database.
    #[cfg(windows)]
    guard
        .family(journal.committed)
        .map_err(|error| input_gate::active(journal, error))?;
    #[cfg(not(windows))]
    guard.family(journal.committed)?;
    for name in MEMBERS {
        let path = app_data.join(name);
        let mut rows = members.iter().filter(|entry| entry.path == path);
        if rows.next().is_none() && guard.member(&path)? || rows.next().is_some() {
            return Err("Incomplete Agent restore journal. Recovery files retained.".into());
        }
    }
    Ok(Some(guard))
}

fn rollback(app_data: &Path, journal: &RestoreJournal) -> Result<(), String> {
    let inputs = input_gate::Guard::pin(app_data, journal)?;
    let layout = rollback_layout::Layout::validate(app_data, journal)?;
    let copies = rollback_copies::SavedSet::capture(app_data, journal, layout)?;
    rollback_checked(app_data, journal, &inputs, &copies)
}

fn rollback_checked(
    app_data: &Path,
    journal: &RestoreJournal,
    inputs: &input_gate::Guard,
    copies: &rollback_copies::SavedSet,
) -> Result<(), String> {
    let agent_root = recovery_root(app_data, journal)?;
    copies.check(&journal.entries)?;
    inputs.verify()?;
    // Delete every new file before recreating old directory/file shapes.
    for entry in &journal.entries {
        no_symlink_ancestors(&entry.path)?;
        if entry.path.is_file() {
            std::fs::remove_file(&entry.path).map_err(|e| e.to_string())?;
        }
    }
    inputs.verify()?;

    plugins::restore::prune_empty_data(app_data, &journal.plugin_owners)?;
    for (index, entry) in journal.entries.iter().enumerate() {
        if entry.existed {
            copies.restore(app_data, index, entry)?;
        } else if entry.path.exists() {
            std::fs::remove_file(&entry.path).map_err(|e| e.to_string())?;
        }
    }
    if let Some(root) = agent_root {
        root.family(true)?;
    }
    inputs.verify()
}

fn lock_mail_restore(
    app_data: &Path,
    paths: impl Iterator<Item = PathBuf>,
) -> Result<Vec<crate::mail::coordination::ProcessLock>, String> {
    use crate::mail::coordination::ProcessLock;
    let paths: std::collections::BTreeSet<_> = paths
        .filter(|path| {
            path.parent() == Some(app_data.join("mail-cache").as_path())
                && path.extension().is_some_and(|ext| ext == "db")
        })
        .collect();
    let mut locks = Vec::new();
    for path in paths {
        locks.push(ProcessLock::access(&path)?);
        locks.push(ProcessLock::try_at(&path, "archive")?.ok_or("Another instance is storing a mailbox being restored; pause its full storage before restarting")?);
    }
    Ok(locks)
}

/// Fail startup rather than opening a partially restored set of databases.
pub fn apply_pending_restore(app_data: &Path) -> Result<(), String> {
    let intent_path = app_data.join(RESTORE_INTENT_FILE);
    let journal_path = app_data.join(JOURNAL_FILE);
    let pending = app_data.join(PENDING_RESTORE_DIR);
    if source::present(&journal_path)? {
        return restart::recover(app_data);
    }
    if !source::present(&intent_path)? {
        return Ok(());
    }
    let (intent, intent_stamp) =
        source::document::<RestoreIntent>(&intent_path, "Invalid restore intent")?;
    #[cfg(windows)]
    if agent::included(&intent.manifest) {
        // Preserve an existing intent and avoid starting a journal or
        // allocating recovery copies for a read-shared staging directory.
        super::resume::check_staging_permissions(app_data, &intent.manifest, true)?;
    }
    super::resume::verify_on_restart(app_data, &intent)?;
    let plugin_entries = plugins::contracts::validate_manifest(&intent.manifest)?;
    if intent.manifest.app_name != "Taomni" {
        return Err("Unsupported restore intent".into());
    }
    let agent_root = if agent::included(&intent.manifest) {
        no_symlink_ancestors(app_data)?;
        let root = Directory::open(app_data)?;
        root.family(true)?;
        Some(root)
    } else {
        None
    };
    #[cfg(windows)]
    let original_stage = if agent_root.is_some() {
        pending_stage::prepare(app_data, &intent)
    } else {
        None
    };
    // Older builds staged identity-only archives and mixed archives with
    // their original manifest. Re-verify the retired member before creating
    // a journal, rotating a generation or touching any live destination.
    let old_mixed_intent = legacy_browser::contains_portable(&intent.manifest);
    if old_mixed_intent {
        let mut portable = intent
            .manifest
            .files
            .iter()
            .filter(|entry| entry.path == legacy_browser::MEMBER);
        let member = portable.next().expect("present legacy member");
        if portable.next().is_some() {
            return Err("Duplicate backup entry".into());
        }
        let src = pending.join(legacy_browser::MEMBER);
        no_symlink_ancestors(&src)?;
        legacy_browser::verify_staged(&src, member, intent.manifest.encrypted)?;
        if intent.manifest.files.len() == 1 {
            std::fs::remove_file(&intent_path).map_err(|e| e.to_string())?;
            std::fs::remove_dir_all(&pending).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    let rdp_pins = super::rdp_pins::stage(app_data, &pending, &intent.manifest)?;
    let has_rdp_projection = rdp_pins.is_some();
    let (_plugin_leases, old_plugin_files) =
        plugins::restore_targets(app_data, &intent.manifest, has_rdp_projection)?;
    plugins::check_restore_dependencies(app_data, &intent.manifest)?;
    let _mail_locks = lock_mail_restore(
        app_data,
        intent
            .manifest
            .files
            .iter()
            .filter(|entry| entry.path != legacy_browser::MEMBER)
            .map(|entry| destination(app_data, &intent.manifest, &entry.path))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter(),
    )?;
    let safety = app_data
        .join("backups")
        .join(format!("restore-{}", uuid::Uuid::new_v4()));
    let legacy = app_data.join("backups/pre_restore_safety_copy");
    let agent_directories = if agent_root.is_some() {
        let parent = app_data.join("backups");
        let parent_pin = agent::private_child(&parent)?;
        let rolling = agent::private_child(&legacy)?;
        rolling.family(true)?;
        Some((Directory::create(&safety)?, rolling, parent_pin))
    } else {
        super::super::policy::create_local_directory(&safety, true).map_err(|e| e.to_string())?;
        None
    };
    let mut journal = RestoreJournal {
        staged_objects_v1: None,
        agent_copies: agent_directories
            .as_ref()
            .map(|(_, rolling, _)| agent_copies::Rotation::capture(&safety, &legacy, rolling))
            .transpose()?,
        entries: vec![],
        committed: false,
        plugin_owners: plugins::restore::restore_owners(app_data, &intent.manifest)?,
        profile_generation: None,
    };
    if has_rdp_projection {
        journal
            .plugin_owners
            .push(taomni_rdp_client_api::SLUG.into());
    }
    let mut mappings = vec![];
    let mut journal_paths = std::collections::BTreeSet::new();
    let mut projected_session = None;
    for entry in &intent.manifest.files {
        if entry.path == legacy_browser::MEMBER {
            continue;
        }
        let mut src = pending.join(&entry.path);
        let dst = destination(app_data, &intent.manifest, &entry.path)?;
        no_symlink_ancestors(&src)?;
        no_symlink_ancestors(&dst)?;
        let _agent_pin = (entry.path == agent::ARCHIVE)
            .then(|| agent::inspect_archive_file(&src))
            .transpose()?;
        if file_sha256(&src).map_err(|e| e.to_string())? != entry.sha256
            || std::fs::metadata(&src).map_err(|e| e.to_string())?.len() != entry.size_bytes
        {
            return Err("Staged restore data changed".into());
        }
        if old_mixed_intent && entry.path == super::legacy_session::MEMBER {
            if projected_session.is_some() {
                return Err("Duplicate backup entry".into());
            }
            let copy = super::legacy_session::copy_old_staging(app_data, &src, entry)?;
            src = copy.database.clone();
            projected_session = Some(copy);
        }
        let sqlite = plugins::contracts::is_sqlite(&plugin_entries, &entry.path);
        let mut paths = vec![dst.clone()];
        if sqlite {
            for suffix in ["-wal", "-shm", "-journal"] {
                paths.push(PathBuf::from(format!("{}{suffix}", dst.display())));
            }
        }
        if entry.path.starts_with("mail-cache/") && entry.path.ends_with(".db") {
            paths.push(crate::mail::coordination::redirect_path(&dst));
            paths.push(dst.with_extension("generation"));
        }
        journal_paths.extend(paths);
        mappings.push((src, dst, sqlite));
    }
    if let Some(pins) = &rdp_pins {
        let dst = app_data.join(taomni_rdp_client_api::PINS_DATABASE);
        journal_paths.insert(dst.clone());
        mappings.push((pins.database.clone(), dst, true));
    }
    journal_paths.extend(old_plugin_files.iter().cloned());
    for (src, dst) in
        plugins::restore::stage_locators(app_data, &pending, &intent.manifest, has_rdp_projection)?
    {
        journal_paths.insert(dst.clone());
        mappings.push((src, dst, false));
    }
    let orchestration = app_data.join("orchestration.db");
    let deletions = mappings
        .iter()
        .any(|(_, dst, _)| dst == &orchestration)
        .then(|| crate::orchestration::retention::restore::before_replace(&orchestration))
        .transpose()?;
    for path in journal_paths {
        no_symlink_ancestors(&path)?;
        let saved = safety.join(journal.entries.len().to_string());
        let existed = match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() && path.starts_with(app_data.join("plugins")) => {
                false
            }
            Ok(metadata) => {
                crate::plugin::data_contract::require_file(&metadata).map_err(|e| e.to_string())?;
                true
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                false
            }
            Err(error) => return Err(error.to_string()),
        };
        if existed && agent::member(app_data, &path) {
            let digest = agent::publish(&path, &saved, None, None, false)?;
            journal.entries.push(RollbackEntry {
                path,
                saved,
                existed,
                saved_sha256: Some(digest),
            });
            continue;
        }
        if existed {
            std::fs::copy(&path, &saved)
                .map_err(|e| format!("Cannot save restore rollback copy: {e}"))?;
            std::fs::OpenOptions::new()
                .write(true)
                .open(&saved)
                .and_then(|file| file.sync_all())
                .map_err(|e| e.to_string())?;
        }
        journal.entries.push(RollbackEntry {
            path,
            saved_sha256: if existed {
                Some(file_sha256(&saved).map_err(|e| e.to_string())?)
            } else {
                None
            },
            saved,
            existed,
        });
    }
    #[cfg(windows)]
    if agent_root.is_some() {
        super::resume::check_staging_permissions(app_data, &intent.manifest, true)?;
    }
    intent_stamp.recheck(&intent_path)?;
    if source::present(&journal_path)? {
        return Err("A different restore journal appeared. Recovery files retained.".into());
    }
    journal.profile_generation = Some(crate::runtime::generation::begin_restore(app_data)?);
    super::super::control::write_json(&journal_path, &journal)?;
    let original = source::Stamp::capture(&journal_path)?;
    original.verify_serialized(&journal)?;
    #[cfg(all(windows, test))]
    if agent_copies::INTERRUPT_UNCOMMITTED.with(|stop| stop.replace(false)) {
        return Err("Hosted interruption before file replacement".into());
    }
    #[cfg(all(windows, test))]
    let mut interrupted = false;
    let apply = (|| -> Result<(), String> {
        for path in &old_plugin_files {
            no_symlink_ancestors(path)?;
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        plugins::restore::prune_empty_data(app_data, &journal.plugin_owners)?;
        for (src, dst, sqlite) in &mappings {
            if dst == &orchestration {
                agent::apply(src, dst, &intent.manifest)?;
            } else {
                replace_file(src, dst)?;
            }
            #[cfg(all(windows, test))]
            if agent_copies::INTERRUPT_FIRST_FILE.with(|stop| stop.replace(false)) {
                interrupted = true;
                return Ok(());
            }
            if dst.parent() == Some(app_data.join("mail-cache").as_path())
                && dst.extension().is_some_and(|ext| ext == "db")
            {
                let redirect = crate::mail::coordination::redirect_path(dst);
                if redirect.exists() {
                    std::fs::remove_file(redirect).map_err(|e| e.to_string())?;
                }
                super::super::control::write_json(
                    &dst.with_extension("generation"),
                    &uuid::Uuid::new_v4().to_string(),
                )?;
            }
            for suffix in if *sqlite {
                &["-wal", "-shm", "-journal"][..]
            } else {
                &[][..]
            } {
                let aux = PathBuf::from(format!("{}{suffix}", dst.display()));
                if aux.exists() {
                    std::fs::remove_file(aux).map_err(|e| e.to_string())?;
                }
            }
        }
        if let Some(local) = &deletions {
            local.after_replace(&orchestration)?;
            if !agent_root
                .as_ref()
                .ok_or("Missing Agent profile guard")?
                .family(true)?
            {
                return Err("The Agent database is missing after replacement".into());
            }
        }
        if mappings
            .iter()
            .any(|(_, dst, _)| *dst == app_data.join("taomni.db"))
        {
            super::super::engine::portable_mail_paths(
                &rusqlite::Connection::open(app_data.join("taomni.db"))
                    .map_err(|e| e.to_string())?,
            )?;
        }
        Ok(())
    })();
    #[cfg(all(windows, test))]
    if interrupted {
        return Err("Hosted interruption after the first file replacement".into());
    }
    // A competing control must not inherit this transaction's authority
    // to roll back, publish a commit or discard the original instruction.
    original.recheck(&journal_path)?;
    intent_stamp.recheck(&intent_path)?;
    if let Err(error) = apply {
        rollback(app_data, &journal).map_err(|e| {
            format!("Restore failed ({error}); rollback also failed ({e}); recovery files retained")
        })?;
        return Err(format!("Restore failed and was rolled back: {error}"));
    }
    journal.committed = true;
    // Only this committing owner still has the authenticated instruction
    // and the entire original staged set. Restart may check, never enroll.
    let staged = committed_stage::Stage::capture(app_data, &journal, Some(&intent_stamp))?;
    if let Some(ref stage) = staged {
        journal.staged_objects_v1 = Some(stage.original_objects(&journal)?);
        original.recheck(&journal_path)?;
        intent_stamp.recheck(&intent_path)?;
        stage.check()?;
    }
    super::super::control::write_json(&journal_path, &journal)?;
    let published = source::Stamp::capture(&journal_path)?;
    published.verify_serialized(&journal)?;
    let finished = agent_copies::finish_checked(app_data, &journal, || {
        if let Some(ref stage) = staged {
            stage.check()?;
        }
        published.recheck(&journal_path)?;
        intent_stamp.recheck(&intent_path)
    })?;
    // Retain the historical safety-copy location for existing users and tooling.
    super::super::policy::create_local_directory(&legacy, true).map_err(|e| e.to_string())?;
    for (saved, name) in agent_copies::desktop_copies(app_data, &journal.entries) {
        std::fs::copy(saved, legacy.join(name)).map_err(|e| e.to_string())?;
    }
    #[cfg(all(windows, test))]
    if agent_copies::INTERRUPT_AFTER_COMPATIBILITY.with(|stop| stop.replace(false)) {
        return Err("Hosted interruption before clearing restore evidence".into());
    }
    agent_copies::check_finished(&finished)?;
    if let Some(ref stage) = staged {
        stage.check()?;
    }
    // Only the initial, fully authorized path can issue this separate
    // receipt. A restart must never vouch for a surviving journal.
    #[cfg(windows)]
    let direct_cleanup = if agent_directories.is_some()
        && agent_copies::save_commit_record(app_data, &intent, &journal)
        && let Some(prepared) = original_stage
    {
        pending_stage::preserve(app_data, &journal, prepared)
    } else {
        None
    };
    intent_stamp.recheck(&intent_path)?;
    published.recheck(&journal_path)?;
    agent_copies::check_finished(&finished)?;
    std::fs::remove_file(&intent_path).map_err(|e| e.to_string())?;
    #[cfg(all(windows, test))]
    if agent_copies::INTERRUPT_AFTER_INTENT.with(|stop| stop.replace(false)) {
        return Err("Hosted interruption after intent removal".into());
    }
    let controls = || {
        published.recheck(&journal_path)?;
        source::Stamp::check_optional(&intent_path, None)?;
        agent_copies::check_finished(&finished)
    };
    committed_stage::clear_initial(
        app_data,
        staged,
        #[cfg(windows)]
        direct_cleanup,
        controls,
    )?;
    #[cfg(all(windows, test))]
    if agent_copies::INTERRUPT_AFTER_CLEANUP.with(|stop| stop.replace(false)) {
        return Err("Hosted interruption after intent and staging cleanup".into());
    }
    controls()?;
    std::fs::remove_file(&journal_path).map_err(|e| e.to_string())?;
    Ok(())
}
