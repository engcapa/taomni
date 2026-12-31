//! The durable generation and the surviving journal are authority-bearing
//! inputs. A bad safety copy must be detected before either is rebound.
use super::{
    JOURNAL_FILE, PENDING_RESTORE_DIR, Path, RESTORE_INTENT_FILE, RestoreJournal, agent_copies,
    committed_stage::Stage,
    input_gate, lock_mail_restore, plugins, recovery_root, rollback_checked,
    rollback_copies::SavedSet,
    rollback_layout::Layout,
    source::{self, Stamp},
};
use crate::backup::control;
use std::fs;

const RECEIPT: &str =
    "Restore evidence changed. Preserve the original controls and backups and stop recovery.";

pub(super) fn recover(root: &Path) -> Result<(), String> {
    let journal_path = root.join(JOURNAL_FILE);
    let intent_path = root.join(RESTORE_INTENT_FILE);
    let (mut journal, old): (_, Stamp) =
        source::document::<RestoreJournal>(&journal_path, "Invalid restore journal")?;
    let layout = (!journal.committed)
        .then(|| Layout::validate(root, &journal))
        .transpose()?;
    let agent_root = recovery_root(root, &journal)?;
    let _owners = plugins::restore::owner_leases(root, &journal.plugin_owners)?;
    let _mail = lock_mail_restore(root, journal.entries.iter().map(|entry| entry.path.clone()))?;
    // Preserve the specific diagnostics for each existing offline review.
    #[cfg(windows)]
    agent_copies::check_numbered_permissions(root, &journal)?;
    #[cfg(windows)]
    super::pending_stage::preflight(root, &journal)?;
    let inputs = input_gate::Guard::pin(root, &journal)?;
    let intent = Stamp::optional(&intent_path)?;
    let copies = layout
        .map(|layout| SavedSet::capture(root, &journal, layout))
        .transpose()?;
    // A committed journal has no rollback. It can still move an older
    // compatibility backup and publish up to four numbered Agent files.
    let rotation = agent_copies::RotationEvidence::capture(root, &journal)?;
    let mut stage = Stage::capture(root, &journal, intent.as_ref())?;
    let check_root = || -> Result<(), String> {
        if let Some(ref directory) = agent_root {
            directory.verify()?;
        }
        Ok(())
    };
    let check_stage = || -> Result<(), String> {
        check_root()?;
        if let Some(ref observed) = stage {
            observed.check()?;
        }
        Ok(())
    };
    // The original control may have been replaced while large saved
    // members were streamed. Never substitute the current path's bytes.
    Stamp::check_optional(&intent_path, intent.as_ref())?;
    old.recheck(&journal_path)?;
    if let Some(ref set) = copies {
        set.check(&journal.entries)?;
    }
    if let Some(ref rotation) = rotation {
        rotation.check()?;
    }
    check_stage()?;
    let next = inputs.checked(|| {
        crate::runtime::generation::recover_restore(root, journal.profile_generation.as_ref())
    })?;
    let published = if journal.profile_generation.as_ref() == Some(&next) {
        // The original already binds the current generation. Preserve its
        // exact serialization and identity until the original cleanup.
        old
    } else {
        journal.profile_generation = Some(next);
        if let Some(ref set) = copies {
            set.check(&journal.entries)?;
        }
        Stamp::check_optional(&intent_path, intent.as_ref())?;
        old.recheck(&journal_path)?;
        if let Some(ref rotation) = rotation {
            rotation.check()?;
        }
        check_stage()?;
        inputs.checked(|| control::write_json(&journal_path, &journal))?;
        let published = Stamp::capture(&journal_path)?;
        published.verify_serialized(&journal)?;
        published
    };
    published.recheck(&journal_path)?;
    Stamp::check_optional(&intent_path, intent.as_ref())?;
    let finished = if let Some(copies) = copies {
        rollback_checked(root, &journal, &inputs, &copies)?;
        None
    } else {
        // Keep the original slot identities taken before the generation
        // changed. Do not recapture a replacement as a new starting point.
        rotation
            .map(|proof| {
                proof.finish(root, &journal, || {
                    check_stage()?;
                    inputs.verify()?;
                    published.recheck(&journal_path)?;
                    Stamp::check_optional(&intent_path, intent.as_ref())
                })
            })
            .transpose()?
    };
    // Consume only the two exact controls resolved above. Neither a
    // later appearance nor the loss of an observed control grants cleanup.
    inputs.verify()?;
    published.recheck(&journal_path)?;
    Stamp::check_optional(&intent_path, intent.as_ref())?;
    check_stage()?;
    if intent.is_some() {
        agent_copies::check_finished(&finished)?;
        fs::remove_file(&intent_path).map_err(|_| RECEIPT)?;
    }
    // Leave the committed journal available on every interrupted prefix.
    // A new file or directory after the last check never authorizes a sweep.
    let controls = || -> Result<(), String> {
        check_root()?;
        inputs.verify()?;
        published.recheck(&journal_path)?;
        Stamp::check_optional(&intent_path, None)?;
        agent_copies::check_finished(&finished)
    };
    if let Some(ref mut observed) = stage {
        observed.clear(controls)?;
    }
    controls()?;
    if let Some(ref observed) = stage {
        observed.check()?;
    }
    fs::remove_file(&journal_path).map_err(|_| RECEIPT)?;
    let pending = root.join(PENDING_RESTORE_DIR);
    if stage.is_none() && inputs.release() && pending.exists() {
        agent_copies::check_finished(&finished)?;
        fs::remove_dir_all(&pending).map_err(|e| e.to_string())?;
    }
    crate::browser::service::on_profile_restored(root);
    Ok(())
}
