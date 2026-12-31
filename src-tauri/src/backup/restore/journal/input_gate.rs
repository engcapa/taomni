//! The restart and the immediate failure path share this guard. It holds
//! read-only handles, never a permission or an authority to retry a restore.
use super::{Path, RestoreJournal};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::pending_agent_restore::RollbackInputs;

#[cfg(any(windows, test))]
const BLOCKED: &str = concat!(
    "Cannot verify the original Agent inputs before rollback. Preserve the private journal, ",
    "instruction, staging, numbered files and rolling folder. Close every Taomni instance. ",
    "With the original complete direct restore only, check taomni-cli orchestration profile-privacy ",
    "--agent-uncommitted-inputs --input-state <unchanged|replacing> --profile-dir \"<absolute-path>\" --json ",
    "if the journal recorded an old rolling Agent family. Use --agent-first-inputs instead only if all ",
    "four Agent roles were originally absent and remain absent in the intact rolling folder. ",
    "Review each source separately. Stop on any missing or changed original, other writer or ",
    "uncertain history. Never recreate files, force access or treat a missing original as an empty slot."
);

#[cfg(any(windows, test))]
fn pin_if<'a, T>(
    committed: bool,
    previous: Option<[Option<&'a str>; 4]>,
    open: impl FnOnce([Option<&'a str>; 4]) -> std::io::Result<T>,
) -> Result<Option<T>, String> {
    if committed {
        return Ok(None);
    }
    previous
        .map(open)
        .transpose()
        .map_err(|_| BLOCKED.to_owned())
}

#[cfg(any(windows, test))]
fn recheck<T>(
    guard: &Option<T>,
    verify: impl FnOnce(&T) -> std::io::Result<()>,
) -> Result<(), String> {
    if let Some(held) = guard {
        verify(held).map_err(|_| BLOCKED.to_owned())?;
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn active(journal: &RestoreJournal, error: String) -> String {
    if !journal.committed && journal.agent_copies.is_some() {
        BLOCKED.to_owned()
    } else {
        error
    }
}

fn after_verification<T>(
    status: Result<(), String>,
    operation: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    status?;
    operation()
}

pub(super) struct Guard {
    #[cfg(windows)]
    held: Option<RollbackInputs>,
}

impl Guard {
    pub(super) fn pin(_root: &Path, _journal: &RestoreJournal) -> Result<Self, String> {
        Ok(Self {
            #[cfg(windows)]
            held: pin_if(
                _journal.committed,
                _journal.agent_copies.as_ref().map(|r| r.previous_digests()),
                |previous| RollbackInputs::pin(_root, previous),
            )?,
        })
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        #[cfg(windows)]
        recheck(&self.held, RollbackInputs::verify)?;
        Ok(())
    }

    // Recheck immediately before each authority-changing operation.
    pub(super) fn checked<T>(
        &self,
        action: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        after_verification(self.verify(), action)
    }

    // Release the handles only at the original cleanup boundary. A
    // previously absent staging path cannot be included in that cleanup.
    pub(super) fn release(self) -> bool {
        #[cfg(windows)]
        return self.held.as_ref().is_none_or(RollbackInputs::had_staging);
        #[cfg(not(windows))]
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn r1521_rotation_controls_scope_precommit_checks_without_reclassifying_old_journals() {
        for (committed, previous) in [(true, Some([None; 4])), (false, None), (true, None)] {
            assert_eq!(
                pin_if::<()>(committed, previous, |_| panic!("outside rollback")).unwrap(),
                None
            );
        }
        recheck::<()>(&None, |_| panic!("no staged claim")).unwrap();
    }

    #[test]
    fn r1521_first_restore_keeps_four_explicit_absences_and_sparse_prior_slots_in_order() {
        for slots in [
            [None; 4],
            [Some("db"), None, Some("shm"), None],
            [Some("db"), Some("wal"), None, Some("journal")],
        ] {
            let result = pin_if(false, Some(slots), Ok).unwrap();
            assert_eq!(result, Some(slots));
        }
    }

    #[test]
    fn r1521_shared_or_changed_inputs_never_become_missing_or_leak_private_paths() {
        for code in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::NotFound,
            io::ErrorKind::InvalidData,
        ] {
            let failure = || Err::<(), _>(io::Error::new(code, "secret path"));
            let error = pin_if(false, Some([None; 4]), |_| failure()).unwrap_err();
            assert_eq!(error, BLOCKED);
            assert!(!error.contains("secret path"));
            assert_eq!(recheck(&Some(()), |_| failure()), Err(error));
        }
    }

    #[test]
    fn r1521_each_checkpoint_revalidates_the_same_original_before_continuing() {
        let mut allowed = true;
        let mut calls = 0;
        let handle = Some(23);
        for _ in 0..3 {
            let result = recheck(&handle, |v| {
                calls += 1;
                assert_eq!(*v, 23);
                if allowed {
                    Ok(())
                } else {
                    Err(io::ErrorKind::InvalidData.into())
                }
            });
            assert_eq!(result.is_ok(), allowed);
            allowed = false;
        }
        assert_eq!(calls, 3);
    }

    #[test]
    fn r1521_startup_guidance_distinguishes_absent_slots_from_loss_and_never_offers_cleanup() {
        for term in [
            "--agent-uncommitted-inputs",
            "--agent-first-inputs",
            "<unchanged|replacing>",
            "originally absent",
            "other writer",
            "Never recreate",
        ] {
            assert!(BLOCKED.contains(term), "{term}");
        }
        for term in [
            "--agent-protect-",
            "--agent-journal-members",
            "--verified-",
            "--confirm-review",
        ] {
            assert!(!BLOCKED.contains(term));
        }
    }

    #[test]
    fn r1521_failed_guard_cannot_advance_recovery_or_hide_the_original_failure() {
        let blocked = recheck(&Some(()), |_| Err(io::ErrorKind::PermissionDenied.into()));
        assert_eq!(
            after_verification::<()>(blocked, || panic!("must not mutate")),
            Err(BLOCKED.into())
        );
        let mut attempts = 0;
        let error = after_verification::<()>(Ok(()), || {
            attempts += 1;
            Err("journal write failed".to_owned())
        });
        assert_eq!(error, Err("journal write failed".into()));
        assert_eq!(attempts, 1);
    }
}
