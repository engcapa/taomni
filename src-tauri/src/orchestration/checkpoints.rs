//! Real Git temporary-index checkpoints (T4 / R3-02, R3-03, CR-04) and re-exported multi-model races.
//!
//! - Initializes temporary `GIT_INDEX_FILE` from `HEAD` tree (when present) so skipped oversized/LFS/submodule/unreadable
//!   files retain their baseline tree object instead of appearing deleted, while genuinely deleted files (both
//!   staged `git rm` and unstaged deletions) are removed from the temporary index.
//! - Any unreadable directory/file, symlink, submodule, LFS pointer, or >10MB file marks completeness `Partial`
//!   so downstream worktree cleanup and in-place restore NEVER drop unpreserved user/worker data.
//! - Restore verifies managed repo/worktree identity from SQLite, binds preview hash to current HEAD + file
//!   versions, rejects non-Git / git-status-failing / unknown / drifted / conflicting targets, and defaults to
//!   creating a real managed Git worktree verifying added, modified, and deleted files.

use super::checkpoint_git::{sync_worktree_to_tree, tree_diff_summary};
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::worktree_mgr::WorktreeManager;
use super::worktrees::{CheckpointCompleteness, RestoreSafetyContext, evaluate_restore_safety};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

pub use super::checkpoint_git::{
    capture_git_checkpoint, compute_in_place_restore_preview_hash, inspect_git_worktree_state,
};
pub use super::races::{
    CreatedRace, RaceContestant, RaceSelectionReceipt, create_multi_model_race,
    create_multi_model_race_in_store, load_race_contestants, select_race_winner,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RestoreMode {
    NewWorktree,
    InPlace,
}

pub const MAX_CHECKPOINT_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub const DEFAULT_CHECKPOINT_QUOTA: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedCheckpoint {
    pub ref_name: String,
    pub tree_oid: String,
    pub thread_id: String,
    pub turn_id: String,
    pub completeness: CheckpointCompleteness,
    pub included_files: usize,
    pub skipped_files: Vec<String>,
    pub pruned_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreviewReport {
    pub tree_oid: String,
    pub target_dir: PathBuf,
    pub target_head_oid: String,
    pub target_version_digest: String,
    pub preview_hash: String,
    pub allow_in_place: bool,
    pub blockers: Vec<String>,
    pub added_files: Vec<String>,
    pub modified_files: Vec<String>,
    pub deleted_files: Vec<String>,
}

impl OrchestrationStore {
    pub fn record_checkpoint(
        &mut self,
        repo_root: &Path,
        cp: &CapturedCheckpoint,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let canon = std::fs::canonicalize(repo_root)
            .map_err(|_| super::checkpoint_publication::invalid())?;
        if cp.ref_name != super::checkpoint_publication::name(&cp.thread_id, &cp.turn_id)? {
            return Err(super::checkpoint_publication::invalid());
        }
        super::checkpoint_publication::verify_tree(&canon, &cp.ref_name, &cp.tree_oid)?;
        let comp_str = match cp.completeness {
            CheckpointCompleteness::Complete => "complete",
            CheckpointCompleteness::Partial => "partial",
            CheckpointCompleteness::Inconsistent => "inconsistent",
            CheckpointCompleteness::Unavailable => "unavailable",
        };
        let skipped_json = serde_json::to_string(&cp.skipped_files)
            .map_err(|_| super::checkpoint_publication::invalid())?;
        let inserted=self.conn
            .execute(
                "INSERT INTO checkpoints
                 (ref_name, tree_oid, repo_root, thread_id, turn_id, completeness, skipped_json, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(ref_name) DO NOTHING",
                params![
                    cp.ref_name,
                    cp.tree_oid,
                    super::checkpoint_git::checked_path(&canon)?,
                    cp.thread_id,
                    cp.turn_id,
                    comp_str,
                    skipped_json,
                    now
                ],
            )
            .map_err(|e| store_err("record checkpoint", e))?;
        if inserted != 1 {
            let same:bool=self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM checkpoints WHERE ref_name=?1 AND tree_oid=?2 AND repo_root=?3
                    AND thread_id=?4 AND turn_id=?5 AND completeness=?6 AND skipped_json=?7)",
                params![cp.ref_name,cp.tree_oid,super::checkpoint_git::checked_path(&canon)?,cp.thread_id,cp.turn_id,comp_str,skipped_json],
                |r|r.get(0)).map_err(|e|store_err("verify existing checkpoint",e))?;
            if !same {
                return Err(super::checkpoint_publication::changed());
            }
        }
        Ok(())
    }

    fn verify_checkpoint_and_repo(
        &self,
        repo_root: &Path,
        tree_oid: &str,
    ) -> Result<(PathBuf, String, CheckpointCompleteness), OrchestrationError> {
        let canon_repo = std::fs::canonicalize(repo_root).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRepoRoot")
        })?;
        let canon_repo_str = super::checkpoint_git::checked_path(&canon_repo)?.to_owned();
        // Identical tree OIDs in two repositories are common. Resolve
        // within this repository before choosing a current checkpoint.
        let row: Option<(String,String)> = self.conn.query_row(
            "SELECT ref_name, completeness FROM checkpoints c WHERE tree_oid = ?1
             AND (repo_root=?2 OR EXISTS(SELECT 1 FROM worktrees w WHERE w.repo_root=?2 AND w.worktree_path=c.repo_root))
             ORDER BY created_at DESC,ref_name LIMIT 1",
            params![tree_oid,canon_repo_str], |r| Ok((r.get(0)?,r.get(1)?))
        ).optional().map_err(|e| store_err("lookup checkpoint",e))?;
        let Some((reference, stored_comp)) = row else {
            let elsewhere: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM checkpoints WHERE tree_oid=?1)",
                    [tree_oid],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("lookup checkpoint origin", e))?;
            if elsewhere {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.checkpointRepoMismatch",
                ));
            }
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.checkpointNotFound",
            ));
        };
        super::checkpoint_publication::verify_tree(&canon_repo, &reference, tree_oid)?;
        let kind = WorktreeManager::run_safe_git(&canon_repo, &["cat-file", "-t", tree_oid])
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::NotFound,
                    false,
                    "orch.error.checkpointTreeMissing",
                )
            })?;
        if kind.trim() != "tree" {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.checkpointTreeMissing",
            ));
        }
        let completeness = match stored_comp.as_str() {
            "complete" => CheckpointCompleteness::Complete,
            "partial" => CheckpointCompleteness::Partial,
            "inconsistent" => CheckpointCompleteness::Inconsistent,
            _ => CheckpointCompleteness::Unavailable,
        };
        Ok((canon_repo, canon_repo_str, completeness))
    }

    fn verify_managed_in_place_target(
        &self,
        canon_repo: &Path,
        canon_repo_str: &str,
        target_dir: &Path,
    ) -> Result<PathBuf, OrchestrationError> {
        let canon_target = std::fs::canonicalize(target_dir).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidRestoreTarget",
            )
        })?;
        // Verify target is either a registered managed worktree belonging to `canon_repo` or `canon_repo` itself.
        let is_registered_wt: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM worktrees WHERE repo_root = ?1 AND worktree_path = ?2)",
                params![canon_repo_str, super::checkpoint_git::checked_path(&canon_target)?],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !is_registered_wt && canon_target != canon_repo {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.restoreTargetUnmanaged",
            ));
        }
        Ok(canon_target)
    }

    /// Generate an authoritative in-place restore preview binding repo, tree, target path,
    /// current HEAD OID, file-version digest, diff summary, and Core-evaluated blockers (R3-03).
    pub fn preview_git_checkpoint_restore(
        &self,
        repo_root: &Path,
        tree_oid: &str,
        target_dir: &Path,
    ) -> Result<RestorePreviewReport, OrchestrationError> {
        let (canon_repo, canon_repo_str, completeness) =
            self.verify_checkpoint_and_repo(repo_root, tree_oid)?;
        let canon_target =
            self.verify_managed_in_place_target(&canon_repo, &canon_repo_str, target_dir)?;
        let (target_head_oid, target_version_digest, has_uncommitted_user_edits) =
            inspect_git_worktree_state(&canon_target)?;
        let preview_hash = compute_in_place_restore_preview_hash(
            &canon_repo,
            tree_oid,
            &canon_target,
            &target_head_oid,
            &target_version_digest,
        );
        let (has_live_process, has_active_ancestor_or_child, is_shared_checkout) =
            self.evaluate_live_restore_risks(&canon_repo, &canon_repo_str, &canon_target);
        let decision = evaluate_restore_safety(&RestoreSafetyContext {
            checkpoint_completeness: completeness,
            has_live_or_unverifiable_process: has_live_process,
            is_shared_checkout,
            has_uncommitted_user_edits,
            has_active_ancestor_or_child,
        });
        let (added_files, modified_files, deleted_files) =
            tree_diff_summary(&canon_repo, &target_head_oid, tree_oid)?;
        Ok(RestorePreviewReport {
            tree_oid: tree_oid.to_string(),
            target_dir: canon_target,
            target_head_oid,
            target_version_digest,
            preview_hash,
            allow_in_place: decision.allow_in_place,
            blockers: decision.blockers,
            added_files,
            modified_files,
            deleted_files,
        })
    }

    fn evaluate_live_restore_risks(
        &self,
        canon_repo: &Path,
        canon_repo_str: &str,
        canon_target: &Path,
    ) -> (bool, bool, bool) {
        let has_live_process: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM dispatches d
                    LEFT JOIN worktrees w ON w.owner_dispatch_id = d.id
                    JOIN tasks t ON t.id = d.task_id
                    JOIN runs r ON r.id = t.run_id
                    WHERE d.state IN ('starting', 'active', 'stopping', 'fenced')
                      AND (w.repo_root = ?1 OR r.project_id = ?1)
                )",
                [canon_repo_str],
                |r| r.get(0),
            )
            .unwrap_or(true);
        let has_active_ancestor_or_child: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM tasks t
                    JOIN runs r ON r.id = t.run_id
                    WHERE r.project_id = ?1 AND t.parent_task_id IS NOT NULL
                      AND t.state IN ('running', 'waiting_input')
                )",
                [canon_repo_str],
                |r| r.get(0),
            )
            .unwrap_or(false);
        let is_shared_checkout = canon_target == canon_repo
            && self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM worktrees WHERE repo_root = ?1 AND quarantined = 0)",
                    [canon_repo_str],
                    |r| r.get::<_, bool>(0),
                )
                .unwrap_or(false);
        (
            has_live_process,
            has_active_ancestor_or_child,
            is_shared_checkout,
        )
    }

    /// Core-verified checkpoint restore (R3-03 / CR-04):
    /// - Default (`NewWorktree`) creates a real **managed Git worktree** (registered in Git + SQLite
    ///   `worktrees`) with exact added, modified, and deleted files matching `tree_oid`.
    /// - `InPlace` verifies managed worktree/repo identity, binds preview hash to live HEAD + file
    ///   versions, blocks on any `git status` error, non-Git dir, drift, or safety blocker, and
    ///   synchronizes added, modified, AND deleted files atomically.
    pub fn restore_git_checkpoint_verified(
        &mut self,
        repo_root: &Path,
        tree_oid: &str,
        mode: RestoreMode,
        requested_target_dir: Option<&Path>,
        confirmed_preview_hash: Option<&str>,
        managed_restore_base: &Path,
    ) -> Result<PathBuf, OrchestrationError> {
        let (canon_repo, canon_repo_str, completeness) =
            self.verify_checkpoint_and_repo(repo_root, tree_oid)?;

        match mode {
            RestoreMode::NewWorktree => {
                let target_dir = if let Some(req_dir) = requested_target_dir {
                    if req_dir.exists()
                        && std::fs::read_dir(req_dir)
                            .map(|mut it| it.next().is_some())
                            .unwrap_or(true)
                    {
                        return Err(OrchestrationError::new(
                            ErrorCode::Conflict,
                            false,
                            "orch.error.restoreTargetNotEmpty",
                        ));
                    }
                    req_dir.to_path_buf()
                } else {
                    std::fs::create_dir_all(managed_restore_base).map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::RuntimeUnavailable,
                            false,
                            "orch.error.restoreDirFailed",
                        )
                    })?;
                    managed_restore_base.join(format!(
                        "restore-{}-{}",
                        &tree_oid[..tree_oid.len().min(8)],
                        uuid::Uuid::new_v4().simple()
                    ))
                };
                if let Some(parent) = target_dir.parent() {
                    std::fs::create_dir_all(parent).map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::RuntimeUnavailable,
                            false,
                            "orch.error.restoreDirFailed",
                        )
                    })?;
                }
                let base_head = WorktreeManager::run_safe_git(&canon_repo, &["rev-parse", "HEAD"])?;
                let restore_branch = format!(
                    "taomni/restore/{}-{}",
                    &tree_oid[..tree_oid.len().min(8)],
                    &uuid::Uuid::new_v4().simple().to_string()[..8]
                );
                let target_str = super::checkpoint_git::checked_path(&target_dir)?.to_owned();
                WorktreeManager::run_safe_git(
                    &canon_repo,
                    &[
                        "worktree",
                        "add",
                        "-b",
                        &restore_branch,
                        "--quiet",
                        "--",
                        &target_str,
                        &base_head,
                    ],
                )?;
                sync_worktree_to_tree(&target_dir, tree_oid)?;
                let canon_wt = std::fs::canonicalize(&target_dir).unwrap_or(target_dir);
                let wt_id = format!("wt-restore-{}", uuid::Uuid::new_v4().simple());
                let _ = self.conn.execute(
                    "INSERT INTO worktrees
                     (id, run_id, task_id, repo_root, worktree_path, branch, base_commit,
                      owner_dispatch_id, setup_digest, quarantined, created_at)
                     VALUES (?1, 'checkpoint-restore', 'checkpoint-restore', ?2, ?3, ?4, ?5, NULL, NULL, 0, ?6)",
                    params![
                        wt_id,
                        canon_repo_str,
                        super::checkpoint_git::checked_path(&canon_wt)?,
                        restore_branch,
                        base_head,
                        super::store::now_ms()
                    ],
                );
                Ok(canon_wt)
            }
            RestoreMode::InPlace => {
                let target_dir = requested_target_dir.ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingRestoreTarget",
                    )
                })?;
                let preview =
                    self.preview_git_checkpoint_restore(&canon_repo, tree_oid, target_dir)?;
                if confirmed_preview_hash != Some(preview.preview_hash.as_str()) {
                    return Err(OrchestrationError::new(
                        ErrorCode::PreviewStale,
                        false,
                        "orch.error.restorePreviewRequired",
                    )
                    .with_details(json!({
                        "expectedPreviewHash": preview.preview_hash,
                        "targetHeadOid": preview.target_head_oid,
                        "allowInPlace": preview.allow_in_place,
                        "blockers": preview.blockers
                    })));
                }
                if !preview.allow_in_place || completeness != CheckpointCompleteness::Complete {
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.inPlaceRestoreBlocked",
                    )
                    .with_details(json!({ "blockers": preview.blockers })));
                }
                sync_worktree_to_tree(&preview.target_dir, tree_oid)?;
                Ok(preview.target_dir)
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "checkpoints_tests.rs"]
mod tests;
