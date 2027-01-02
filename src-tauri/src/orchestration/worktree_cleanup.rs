//! Exact-checkout retirement. Commit the intent before touching Git. An
//! interrupted operation remains blocked until reviewed, never resubmitted.
use super::*;
use crate::orchestration::artifact_retirement::cleanup::Origin;
use crate::orchestration::{checkpoint_git, store::OrchestrationStore};
use rusqlite::OptionalExtension;
#[path = "worktree_race_hold.rs"]
mod race_hold;
#[path = "worktree_stage_hold.rs"]
mod staging;

pub(in crate::orchestration) fn verify_linked_checkout(
    repo: &Path,
    path: &Path,
    branch: &str,
) -> Result<(), OrchestrationError> {
    let unsafe_rollback = || conflict("orch.error.worktreeModifiedAfterCapture");
    let git = WorktreeManager::run_safe_git;
    let full_ref = format!("refs/heads/{branch}");
    let common = |cwd: &Path| -> Result<PathBuf, OrchestrationError> {
        std::fs::canonicalize(git(
            cwd,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?)
        .map_err(|_| unsafe_rollback())
    };
    if path.is_symlink()
        || path.join(".git").is_symlink()
        || !path.join(".git").is_file()
        || common(path)? != common(repo)?
        || std::fs::canonicalize(git(path, &["rev-parse", "--show-toplevel"])?)
            .map_err(|_| unsafe_rollback())?
            != std::fs::canonicalize(path).map_err(|_| unsafe_rollback())?
        || git(path, &["symbolic-ref", "HEAD"])? != full_ref
    {
        return Err(unsafe_rollback());
    }
    Ok(())
}

fn conflict(key: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, key)
}

#[derive(PartialEq, Eq)]
struct Checkout {
    racing: bool,
    repo: String,
    path: String,
    branch: String,
    base: String,
    setup: Option<String>,
    owner: String,
    task: String,
}

fn checkout(store: &OrchestrationStore, id: &str) -> Result<Checkout, OrchestrationError> {
    let racing = race_hold::registered(&store.conn, id)
        .map_err(|e| store_err("check race checkout registration", e))?;
    let (row, quarantine, settled) = store
        .conn
        .query_row(
            "SELECT w.repo_root,w.worktree_path,w.branch,w.base_commit,w.setup_digest,
                coalesce(w.owner_dispatch_id,''),w.task_id,
                w.quarantined OR EXISTS(SELECT 1 FROM settings WHERE key='worktree.cleanup.v1.'||w.id),
                EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
                  WHERE d.id=w.owner_dispatch_id AND d.task_id=w.task_id AND t.run_id=w.run_id
                  AND d.state='settled' AND d.slot_held=0 AND d.settled_at IS NOT NULL)
         FROM worktrees w WHERE w.id=?1",
            [id],
            |r| {
                Ok((
                    Checkout {
                        racing,
                        repo: r.get(0)?,
                        path: r.get(1)?,
                        branch: r.get(2)?,
                        base: r.get(3)?,
                        setup: r.get(4)?,
                        owner: r.get(5)?,
                        task: r.get(6)?,
                    },
                    r.get::<_, bool>(7)?,
                    r.get::<_, bool>(8)?,
                ))
            },
        )
        .optional()
        .map_err(|e| store_err("verify checkout owner", e))?
        .ok_or_else(|| {
            OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.worktreeNotFound")
        })?;
    if quarantine {
        return Err(conflict("orch.error.worktreeQuarantined"));
    }
    if !settled
        || row.owner.is_empty()
        || !(row.branch.starts_with("taomni/") || row.branch.starts_with("race/"))
    {
        return Err(conflict("orch.error.worktreeStillOwned"));
    }
    #[cfg(unix)]
    crate::orchestration::document_undo::retirement::verify(store, &row.owner)
        .map_err(|_| conflict("orch.error.documentUndoUnknown"))?;
    Ok(row)
}

fn reserve(
    store: &OrchestrationStore,
    id: &str,
    expected: &Checkout,
    fp: &str,
) -> Result<String, OrchestrationError> {
    if checkout(store, id)? != *expected {
        return Err(conflict("orch.error.worktreeStillOwned"));
    }
    let intent = json!({"state":"pending","dispatch":expected.owner,"fingerprint":fp,
        "generation":store.generation(),"id":uuid::Uuid::new_v4().to_string()})
    .to_string();
    let inserted=store.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES('worktree.cleanup.v1.'||?1,?2,?3)
         ON CONFLICT(key) DO NOTHING",params![id,intent,now_ms()])
        .map_err(|e|store_err("reserve worktree cleanup",e))?;
    if inserted != 1 {
        return Err(conflict("orch.error.worktreeQuarantined"));
    }
    Ok(intent)
}

fn finish(store: &OrchestrationStore, id: &str, intent: &str) -> Result<(), OrchestrationError> {
    let updated=store.conn.execute(
        "UPDATE settings SET value_json=json_set(value_json,'$.state','removed'),updated_at=?3
         WHERE key='worktree.cleanup.v1.'||?1 AND value_json=?2 AND json_extract(value_json,'$.state')='pending'
         AND json_type(value_json,'$.stageHold') IS NULL AND json_extract(value_json,'$.generation')=?4",params![id,intent,now_ms(),store.generation()])
        .map_err(|e|store_err("record worktree cleanup",e))?;
    if updated != 1 {
        return Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.worktreeRemoveFailed",
        ));
    }
    Ok(())
}

impl WorktreeManager {
    /// Clean up an isolated attempt worktree ONLY when:
    /// - OS exit is confirmed, worktree is not quarantined, owning dispatch is terminal
    /// - Git status & HEAD queries succeed (never silently falling back to clean!)
    /// - Any dirty/ahead worktree has a `complete` artifact with ZERO skipped files AND matching
    ///   post-capture content fingerprint (blocking cleanup on post-capture edits or unreadable files!)
    /// - `git worktree remove` succeeds (NEVER blind `remove_dir_all` on Git failure!) (R3-02 / CR-06).
    pub fn safe_cleanup(
        &self,
        service: &OrchestrationService,
        worktree_id: &str,
        exit_proof: &ProcessExitProof,
    ) -> Result<(), OrchestrationError> {
        if !exit_proof.confirmed_exited {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.exitNotConfirmed",
            ));
        }
        let row = service.commit(|store| checkout(store, worktree_id))?;
        let canon_repo =
            std::fs::canonicalize(&row.repo).map_err(|_| conflict("orch.error.invalidRepoRoot"))?;
        let repo_lock = self.lock_for_repo(&canon_repo);
        let _guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());
        let wt = PathBuf::from(&row.path);
        let setup_digest = &row.setup;
        if wt == canon_repo {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.cannotRemoveSourceRepo",
            ));
        }
        if !wt.is_dir() {
            self.quarantine_worktree(service, worktree_id);
            return Err(conflict("orch.error.worktreeStatusCheckFailed"));
        }
        #[cfg(unix)]
        let inspect_index = || {
            crate::orchestration::git_branch_read::retained::IndexGuard::inspect(&canon_repo, &wt)
                .map_err(|_| conflict("orch.error.worktreeStatusCheckFailed"))
        };
        #[cfg(unix)]
        let initial =
            inspect_index().inspect_err(|_| self.quarantine_worktree(service, worktree_id))?;
        #[cfg(unix)]
        let extended = initial.hold()
            || service
                .commit(|s| {
                    crate::orchestration::artifact_retirement::staging::requires_hold(
                        s,
                        worktree_id,
                    )
                })
                .inspect_err(|_| self.quarantine_worktree(service, worktree_id))?;
        #[cfg(not(unix))]
        let extended = false;
        // R4-05 / R3-02: Status, HEAD, readability, ref-OID, AND live-tree checks MUST ALL match!
        let status_bytes = Self::run_safe_git_bytes(
            &wt,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )
        .map_err(|_| {
            self.quarantine_worktree(service, worktree_id);
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeStatusCheckFailed",
            )
        })?;
        let head = Self::run_safe_git(&wt, &["rev-parse", "--verify", "HEAD"]).map_err(|_| {
            self.quarantine_worktree(service, worktree_id);
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeStatusCheckFailed",
            )
        })?;
        let current_fp = compute_worktree_content_fingerprint(&wt).map_err(|e| {
            self.quarantine_worktree(service, worktree_id);
            e
        })?;
        let inputs_unchanged = || -> Result<(), OrchestrationError> {
            let ignored = Self::run_safe_git_bytes(
                &wt,
                &[
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "-z",
                ],
            )?;
            let s = service.store_guard()?;
            if !inputs::copied(
                &s,
                worktree_id,
                &canon_repo,
                &wt,
                setup_digest.as_deref(),
                &ignored,
            )? {
                return Err(conflict("orch.error.worktreeArtifactIncomplete"));
            }
            Ok(())
        };
        if inputs_unchanged().is_err() {
            self.quarantine_worktree(service, worktree_id);
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeArtifactIncomplete",
            ));
        }
        let dirty = !status_bytes.is_empty() || extended;
        // Extended indexes never qualify for automatic removal, even if
        // an ignored entry or "skip-worktree" masks a different disk copy.
        let staged = staging::reason(&status_bytes).or(extended.then_some("unresolved"));
        let ahead = head != row.base;
        if dirty || ahead {
            let art: Option<(String, String, String, String, String)> = service
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT completeness, skipped_json, status_fingerprint, artifact_ref, tree_oid
                                 FROM worktree_artifacts WHERE worktree_id = ?1 AND task_id=?2 AND dispatch_id=?3",
                                params![worktree_id,row.task,row.owner],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                            )
                            .optional()
                            .map_err(|e| e.to_string())
                    })
                    .unwrap_or(None);
            let Some((completeness, skipped_json, saved_fp, artifact_ref, saved_tree_oid)) = art
            else {
                self.quarantine_worktree(service, worktree_id);
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeArtifactsNotPreserved",
                ));
            };
            let skipped = serde_json::from_str::<Vec<String>>(&skipped_json);
            if artifact_ref != format!("refs/taomni/artifacts/{}/{}", row.task, row.owner) {
                self.quarantine_worktree(service, worktree_id);
                return Err(conflict("orch.error.worktreeArtifactRefMismatch"));
            }
            let ref_tree = Self::run_safe_git(
                &canon_repo,
                &["rev-parse", "--verify", &format!("{artifact_ref}^{{tree}}")],
            )
            .ok();
            if completeness != "complete" || !skipped.is_ok_and(|files| files.is_empty()) {
                self.quarantine_worktree(service, worktree_id);
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeArtifactIncomplete",
                ));
            }
            if ref_tree.as_deref() != Some(saved_tree_oid.as_str()) {
                self.quarantine_worktree(service, worktree_id);
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeArtifactRefMismatch",
                ));
            }
            if saved_fp.is_empty() || saved_fp != current_fp {
                self.quarantine_worktree(service, worktree_id);
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeModifiedAfterCapture",
                ));
            }
            // A staged version that the worktree publication did not
            // preserve must never reach removal. Avoid building another
            // temporary index or writing any more shared Git objects.
            if staged.is_none() {
                let (live_tree_oid, _, live_skipped) =
                    checkpoint_git::compute_live_worktree_tree_oid(&wt).map_err(|e| {
                        self.quarantine_worktree(service, worktree_id);
                        e
                    })?;
                if !live_skipped.is_empty() || live_tree_oid != saved_tree_oid {
                    self.quarantine_worktree(service, worktree_id);
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.worktreeContentMismatch",
                    ));
                }
            }
        } else {
            let (tree, _, skipped) = checkpoint_git::compute_live_worktree_tree_oid(&wt)?;
            if !skipped.is_empty()
                || tree
                    != Self::run_safe_git(
                        &canon_repo,
                        &["rev-parse", "--verify", &format!("{head}^{{tree}}")],
                    )?
            {
                self.quarantine_worktree(service, worktree_id);
                return Err(conflict("orch.error.worktreeContentMismatch"));
            }
        }
        let verify = || {
            verify_linked_checkout(&canon_repo, &wt, &row.branch)?;
            #[cfg(unix)]
            if inspect_index()? != initial {
                return Err(conflict("orch.error.worktreeModifiedAfterCapture"));
            }
            inputs_unchanged()?;
            if compute_worktree_content_fingerprint(&wt)? != current_fp {
                return Err(conflict("orch.error.worktreeModifiedAfterCapture"));
            }
            Ok(())
        };
        verify().inspect_err(|_| self.quarantine_worktree(service, worktree_id))?;

        // Only a verified local checkout can obtain a receipt that
        // permits an interrupted cleanup to be closed. A held index
        // cannot be closed through that separate recovery path.
        let origin = Origin::observe(&canon_repo, &wt, &row.branch, &head, exit_proof).ok();
        let intent = service
            .commit(|s| {
                #[cfg(unix)]
                if staged.is_none()
                    && crate::orchestration::artifact_retirement::staging::requires_hold(
                        s,
                        worktree_id,
                    )?
                {
                    return Err(conflict("orch.error.worktreeModifiedAfterCapture"));
                }
                let intent = race_hold::reserve_checked(
                    s,
                    worktree_id,
                    &row,
                    &current_fp,
                    dirty,
                    ahead,
                    staged,
                )?;
                if let Some(origin) = &origin {
                    origin.record(s, worktree_id, &intent, false)?;
                }
                Ok(intent)
            })
            .inspect_err(|_| {
                if staged.is_some() {
                    staging::isolate(service, worktree_id, &row);
                }
            })?;
        if staged.is_some() {
            return Err(conflict("orch.error.worktreeArtifactIncomplete"));
        }
        // Never prune the repository. Other linked checkouts can be offline.
        let result = (|| {
            verify()?;
            if let Some(origin) = &origin {
                origin.before_removal()?;
            }
            #[cfg(unix)]
            if inspect_index()? != initial {
                return Err(conflict("orch.error.worktreeModifiedAfterCapture"));
            }
            let mut args = vec!["worktree", "remove"];
            if dirty {
                args.push("--force");
            }
            args.extend(["--", row.path.as_str()]);
            Self::run_safe_git(&canon_repo, &args)
                .map_err(|_| conflict("orch.error.worktreeRemoveFailed"))?;
            if !matches!(wt.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
                return Err(conflict("orch.error.worktreeRemoveFailed"));
            }
            // Separate Git's successful outcome from the ledger transition.
            // A crash before this point can only be recorded as unexplained
            // absence. It will never authorize a replacement removal.
            if let Some(origin) = &origin {
                origin.missing()?;
                service.commit(|s| origin.record(s, worktree_id, &intent, true))?;
            }
            service.commit(|s| {
                finish(s, worktree_id, &intent)?;
                if origin.is_some() {
                    Origin::forget(s, worktree_id)?;
                }
                Ok(())
            })
        })();
        result.inspect_err(|_| self.quarantine_worktree(service, worktree_id))
    }

    pub(super) fn quarantine_worktree(&self, service: &OrchestrationService, worktree_id: &str) {
        let _ = service.commit(|s| {
            s.conn
                .execute(
                    "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                    [worktree_id],
                )
                .map_err(|e| store_err("quarantine worktree", e))?;
            Ok(())
        });
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn r71_retirement_requires_exact_settled_owner_and_single_durable_intent() {
    use super::tests::{mark_dispatch_settled, setup_settled_dispatch};
    let service = OrchestrationService::open_in_memory("generation").unwrap();
    let (run, task, owner) = setup_settled_dispatch(&service, Path::new("repo"));
    service.commit(|s| {
        s.conn.execute(
            "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,created_at)
             VALUES('w',?1,?2,'repo','checkout','taomni/fixture','oid',1)",params![run,task]).unwrap();
        assert!(checkout(s,"w").is_err());
        s.conn.execute("UPDATE worktrees SET owner_dispatch_id='missing'",[]).unwrap();
        assert!(checkout(s,"w").is_err());
        s.conn.execute("UPDATE worktrees SET owner_dispatch_id=?1",[&owner]).unwrap();
        assert!(checkout(s,"w").is_err());
        Ok(())
    }).unwrap();
    mark_dispatch_settled(&service, &owner);
    let row = service.commit(|s| checkout(s, "w")).unwrap();
    service
        .commit(|s| {
            s.conn
                .execute("UPDATE worktrees SET branch='taomni/other'", [])
                .unwrap();
            assert!(reserve(s, "w", &row, "fp").is_err());
            s.conn
                .execute("UPDATE worktrees SET branch='taomni/fixture'", [])
                .unwrap();
            Ok(())
        })
        .unwrap();
    let intent = service.commit(|s| reserve(s, "w", &row, "fp")).unwrap();
    assert!(service.commit(|s| reserve(s, "w", &row, "fp")).is_err());
    assert!(service.commit(|s| finish(s, "w", "stale")).is_err());
    service.commit(|s| finish(s, "w", &intent)).unwrap();
    assert!(service.commit(|s| finish(s, "w", &intent)).is_err());
    assert!(service.commit(|s| reserve(s, "w", &row, "fp")).is_err());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn r91_interrupted_undo_blocks_retirement_even_after_a_clean_initial_check() {
    use super::tests::{mark_dispatch_settled, setup_settled_dispatch};
    use crate::orchestration::{document_undo, provider_private};
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().canonicalize().unwrap();
    let tree = profile.join("tree");
    std::fs::create_dir(&tree).unwrap();
    let leaf = tree.join("doc.md");
    std::fs::write(&leaf, "edited").unwrap();
    let vault = profile.join("document-undo");
    provider_private::ensure_private_directory(&vault).unwrap();
    let saved = vault.join(".taomni-undo-one");
    provider_private::write_private_file(&saved, b"original").unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let (run, task, dispatch) = setup_settled_dispatch(&service, &tree);
    mark_dispatch_settled(&service, &dispatch);
    let digest = |s: &str| hex::encode(Sha256::digest(s.as_bytes()));
    let mut receipt = json!({"undoBackupPath":saved,"sha256":digest("edited")});
    let args = json!({
        "action":"document.edit","worktreeRoot":tree,"path":"doc.md",
        "expectedSha256":digest("original")
    });
    let row = service
        .commit(|store| {
            store
                .conn
                .execute(
                    "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,
             base_commit,owner_dispatch_id,created_at)
             VALUES('w',?1,?2,'repo',?3,'taomni/fixture','oid',?4,1)",
                    params![run, task, tree.to_str().unwrap(), dispatch],
                )
                .unwrap();
            document_undo::register(
                store,
                &profile,
                &args,
                "binding",
                &mut receipt,
                Some(&dispatch),
                2,
            )?;
            checkout(store, "w")
        })
        .unwrap();
    let id = receipt["undoId"].as_str().unwrap();
    let held = vault.join(format!(".taomni-recover-{id}"));
    std::fs::rename(&leaf, &held).unwrap();
    assert!(service.commit(|s| reserve(s, "w", &row, "fp")).is_err());
    assert!(!leaf.exists());
    assert_eq!(std::fs::read_to_string(&held).unwrap(), "edited");
    std::fs::rename(&held, &leaf).unwrap();
    std::fs::write(&saved, "replaced").unwrap();
    assert!(service.commit(|s| reserve(s, "w", &row, "fp")).is_err());
    std::fs::write(&saved, "original").unwrap();
    assert!(service.commit(|s| reserve(s, "w", &row, "fp")).is_ok());
}
