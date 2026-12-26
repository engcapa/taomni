//! Per-attempt isolated Git worktree provisioning, `.taomni/worktree.json` setup approval gate,
//! allowlisted ignored-file copying, integrity-verified artifact preservation, and quarantine-safe
//! cleanup (§7 / TASK-08, CR-06, R3-02).

use super::actor_io::ProcessExitProof;
use super::contract::{ErrorCode, OrchestrationError};
use super::controlled_exec::resolve_contained_path;
use super::scheduler::store_err;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::worktrees::{
    CheckpointCompleteness, SetupApprovalBinding, WorktreeConfig,
    parse_and_validate_worktree_config, verify_setup_trust,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub use super::checkpoint_git::compute_worktree_content_fingerprint;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionedWorktree {
    pub worktree_id: String,
    pub repo_root: PathBuf,
    pub worktree_path: PathBuf,
    pub base_commit: String,
    pub branch: String,
    pub setup_config: Option<(WorktreeConfig, String)>,
    pub copied_ignored: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreservedWorktreeArtifact {
    pub worktree_id: String,
    pub artifact_ref: String,
    pub tree_oid: String,
    pub dirty_preserved: bool,
    pub completeness: CheckpointCompleteness,
    pub skipped_files: Vec<String>,
    pub status_fingerprint: String,
    pub fully_preserved: bool,
    pub snapshot_ids: Vec<String>,
}

fn sanitize_branch_part(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/') {
                c
            } else {
                '-'
            }
        })
        .collect();
    cleaned.trim_matches('/').trim_matches('-').to_string()
}

/// Serializes git worktree add/remove per repository root to avoid lockfile contention (§7).
#[derive(Default)]
pub struct WorktreeManager {
    repo_locks: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl WorktreeManager {
    fn lock_for_repo(&self, canon_repo: &Path) -> Arc<Mutex<()>> {
        let mut map = self.repo_locks.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(canon_repo.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub fn run_safe_git_bytes(cwd: &Path, args: &[&str]) -> Result<Vec<u8>, OrchestrationError> {
        let out = Command::new("git")
            .env_clear()
            .current_dir(cwd)
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "")
            .args([
                "-c",
                "core.quotePath=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "submodule.recurse=false",
            ])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.gitMissing",
                )
                .with_details(json!({ "reason": e.to_string() }))
            })?;
        if !out.status.success() {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.gitCommandFailed",
            )
            .with_details(json!({
                "stderr": String::from_utf8_lossy(&out.stderr).trim().to_string()
            })));
        }
        Ok(out.stdout)
    }

    pub fn run_safe_git_raw(cwd: &Path, args: &[&str]) -> Result<String, OrchestrationError> {
        String::from_utf8(Self::run_safe_git_bytes(cwd, args)?).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeUnreadableFile",
            )
        })
    }

    pub fn run_safe_git(cwd: &Path, args: &[&str]) -> Result<String, OrchestrationError> {
        let mut value = Self::run_safe_git_raw(cwd, args)?;
        if value.ends_with('\n') {
            value.pop();
            #[cfg(windows)]
            if value.ends_with('\r') {
                value.pop();
            }
        }
        Ok(value)
    }

    /// Resolve and pin `base_ref` to an immutable 40-char commit OID, create a fresh isolated
    /// named-branch linked worktree for `dispatch_id`, inspect `.taomni/worktree.json`, and record it in SQLite.
    #[allow(clippy::too_many_arguments)]
    pub fn provision_attempt(
        &self,
        service: &OrchestrationService,
        worktree_base_dir: &Path,
        repo_root: &Path,
        base_ref: &str,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        branch: &str,
        approved_setup: Option<&SetupApprovalBinding>,
    ) -> Result<ProvisionedWorktree, OrchestrationError> {
        let canon_repo = std::fs::canonicalize(repo_root).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRepoRoot")
        })?;
        let repo_lock = self.lock_for_repo(&canon_repo);
        let _guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());

        if base_ref.trim().is_empty() || base_ref.starts_with('-') {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidBaseRef",
            ));
        }
        let base_commit = Self::run_safe_git(
            &canon_repo,
            &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
        )?;
        if base_commit.len() != 40 || !base_commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidCommit",
            ));
        }

        let wt_dir = worktree_base_dir.join(run_id).join(dispatch_id);
        if wt_dir.exists() {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeAlreadyExists",
            ));
        }
        if let Some(parent) = wt_dir.parent() {
            std::fs::create_dir_all(parent).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.worktreeDirCreate",
                )
            })?;
        }
        let repo_str = super::checkpoint_git::checked_path(&canon_repo)?;
        let wt_str = super::checkpoint_git::checked_path(&wt_dir)?.to_owned();
        let clean_branch = sanitize_branch_part(branch);
        let disp_short: String = dispatch_id.chars().take(12).collect();
        let attempt_branch = if clean_branch.is_empty() {
            format!("taomni/attempt/{disp_short}")
        } else {
            format!("taomni/{clean_branch}/{disp_short}")
        };
        Self::run_safe_git(
            &canon_repo,
            &[
                "worktree",
                "add",
                "-b",
                &attempt_branch,
                "--quiet",
                "--",
                &wt_str,
                &base_commit,
            ],
        )?;

        let cfg_path = wt_dir.join(".taomni/worktree.json");
        let mut setup_config = None;
        let mut copied_ignored = Vec::new();
        if cfg_path.is_file() {
            let raw = std::fs::read_to_string(&cfg_path).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidWorktreeConfig",
                )
            })?;
            let (cfg, digest) = parse_and_validate_worktree_config(&raw)?;
            if !cfg.setup.is_empty() {
                if let Some(binding) = approved_setup {
                    verify_setup_trust(binding, &repo_str, &base_commit, &digest, "local")?;
                }
            }
            for rel in &cfg.copy_ignored {
                let src = resolve_contained_path(&canon_repo, Path::new(rel), true);
                if let Ok(src_file) = src {
                    if src_file.is_file() {
                        let dst = resolve_contained_path(&wt_dir, Path::new(rel), false)?;
                        if let Some(p) = dst.parent() {
                            let _ = std::fs::create_dir_all(p);
                        }
                        if std::fs::copy(&src_file, &dst).is_ok() {
                            copied_ignored.push(rel.clone());
                        }
                    }
                }
            }
            setup_config = Some((cfg, digest));
        }

        let wt_id = format!("wt-{dispatch_id}");
        let setup_digest = setup_config.as_ref().map(|(_, d)| d.clone());
        service.commit(|store| {
            store
                .conn
                .execute(
                    "INSERT INTO worktrees
                     (id, run_id, task_id, repo_root, worktree_path, branch, base_commit,
                      owner_dispatch_id, setup_digest, quarantined, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)",
                    params![
                        wt_id,
                        run_id,
                        task_id,
                        repo_str,
                        wt_str,
                        attempt_branch,
                        base_commit,
                        dispatch_id,
                        setup_digest,
                        now_ms()
                    ],
                )
                .map_err(|e| store_err("record provisioned worktree", e))?;
            Ok(())
        })?;

        Ok(ProvisionedWorktree {
            worktree_id: wt_id,
            repo_root: canon_repo,
            worktree_path: wt_dir,
            base_commit,
            branch: attempt_branch,
            setup_config,
            copied_ignored,
        })
    }

    /// Persist uncommitted worktree edits and real Git diffs to immutable refs & `review_snapshots`
    /// BEFORE cleanup, bracketing capture with pre/post fingerprints so mid-capture edits mark
    /// `Inconsistent` and quarantine the worktree (R4-05 / R3-02 / CR-06).
    pub fn preserve_attempt_artifacts(
        &self,
        service: &OrchestrationService,
        worktree: &ProvisionedWorktree,
        task_id: &str,
        dispatch_id: &str,
        now: i64,
    ) -> Result<PreservedWorktreeArtifact, OrchestrationError> {
        self.preserve_attempt_artifacts_inner(service, worktree, task_id, dispatch_id, now, None)
    }

    #[cfg(test)]
    pub(crate) fn preserve_attempt_artifacts_with_hook(
        &self,
        service: &OrchestrationService,
        worktree: &ProvisionedWorktree,
        task_id: &str,
        dispatch_id: &str,
        now: i64,
        mid_capture_hook: &dyn Fn(&Path),
    ) -> Result<PreservedWorktreeArtifact, OrchestrationError> {
        self.preserve_attempt_artifacts_inner(
            service,
            worktree,
            task_id,
            dispatch_id,
            now,
            Some(mid_capture_hook),
        )
    }

    fn preserve_attempt_artifacts_inner(
        &self,
        service: &OrchestrationService,
        worktree: &ProvisionedWorktree,
        task_id: &str,
        dispatch_id: &str,
        now: i64,
        mid_capture_hook: Option<&dyn Fn(&Path)>,
    ) -> Result<PreservedWorktreeArtifact, OrchestrationError> {
        // R4-05: Lossless NUL-delimited status and pre-capture fingerprint BEFORE tree capture!
        let status_bytes = Self::run_safe_git_bytes(
            &worktree.worktree_path,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )?;
        let dirty = !status_bytes.is_empty();
        let pre_fp = compute_worktree_content_fingerprint(&worktree.worktree_path);

        let cp = super::checkpoints::capture_git_checkpoint(
            &worktree.worktree_path,
            &format!("artifacts-{task_id}"),
            dispatch_id,
            50,
        )?;
        let artifact_ref = format!("refs/taomni/artifacts/{task_id}/{dispatch_id}");
        Self::run_safe_git(
            &worktree.repo_root,
            &["update-ref", &artifact_ref, &cp.tree_oid],
        )?;
        let ref_tree = Self::run_safe_git(
            &worktree.repo_root,
            &["rev-parse", "--verify", &format!("{artifact_ref}^{{tree}}")],
        )?;
        let ref_matches = ref_tree == cp.tree_oid;

        if let Some(hook) = mid_capture_hook {
            hook(&worktree.worktree_path);
        }
        let post_fp = compute_worktree_content_fingerprint(&worktree.worktree_path);
        let (status_fingerprint, completeness) = match (pre_fp, post_fp) {
            (Ok(before), Ok(after)) if before == after => {
                if !ref_matches {
                    (String::new(), CheckpointCompleteness::Inconsistent)
                } else if cp.completeness == CheckpointCompleteness::Complete
                    && cp.skipped_files.is_empty()
                {
                    (after, CheckpointCompleteness::Complete)
                } else {
                    (after, CheckpointCompleteness::Partial)
                }
            }
            (Ok(_), Ok(_)) => (String::new(), CheckpointCompleteness::Inconsistent),
            _ => (String::new(), CheckpointCompleteness::Partial),
        };
        let fully_preserved = completeness == CheckpointCompleteness::Complete
            && cp.skipped_files.is_empty()
            && ref_matches
            && !status_fingerprint.is_empty();

        let mut changed_files = Vec::new();
        for path in super::checkpoint_git::parse_porcelain_z_paths(&status_bytes)? {
            if worktree.worktree_path.join(&path).is_file() {
                changed_files.push(path);
            }
        }
        if let Ok(diff_bytes) = Self::run_safe_git_bytes(
            &worktree.worktree_path,
            &["diff", "-z", "--name-only", &worktree.base_commit, "HEAD"],
        ) {
            for f in super::checkpoint_git::parse_nul_paths(&diff_bytes)? {
                if !changed_files.iter().any(|x| x == &f)
                    && worktree.worktree_path.join(&f).is_file()
                {
                    changed_files.push(f);
                }
            }
        }

        let mut snapshot_ids = Vec::new();
        for rel in changed_files {
            if let Ok(snap) = service.commit(|s| {
                super::diff_review::capture_git_diff_snapshot(
                    s,
                    task_id,
                    &worktree.worktree_path,
                    &worktree.base_commit,
                    &rel,
                    None,
                    now,
                )
            }) {
                snapshot_ids.push(snap.snapshot_id);
            }
        }

        let first_snap = snapshot_ids.first().cloned();
        let comp_str = match completeness {
            CheckpointCompleteness::Complete => "complete",
            CheckpointCompleteness::Partial => "partial",
            CheckpointCompleteness::Inconsistent => "inconsistent",
            CheckpointCompleteness::Unavailable => "unavailable",
        };
        let skipped_json = serde_json::to_string(&cp.skipped_files).unwrap_or_else(|_| "[]".into());
        service.commit(|s| {
            s.conn
                .execute(
                    "INSERT INTO worktree_artifacts
                     (worktree_id, task_id, dispatch_id, artifact_ref, tree_oid, dirty_preserved,
                      snapshot_id, preserved_at_ms, completeness, skipped_json, status_fingerprint)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(worktree_id) DO UPDATE SET
                       artifact_ref = excluded.artifact_ref,
                       tree_oid = excluded.tree_oid,
                       dirty_preserved = excluded.dirty_preserved,
                       snapshot_id = COALESCE(excluded.snapshot_id, worktree_artifacts.snapshot_id),
                       preserved_at_ms = excluded.preserved_at_ms,
                       completeness = excluded.completeness,
                       skipped_json = excluded.skipped_json,
                       status_fingerprint = excluded.status_fingerprint",
                    params![
                        worktree.worktree_id,
                        task_id,
                        dispatch_id,
                        artifact_ref,
                        cp.tree_oid,
                        if dirty { 1 } else { 0 },
                        first_snap,
                        now,
                        comp_str,
                        skipped_json,
                        status_fingerprint
                    ],
                )
                .map_err(|e| store_err("record preserved worktree artifact", e))?;
            if !fully_preserved {
                s.conn
                    .execute(
                        "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                        [&worktree.worktree_id],
                    )
                    .map_err(|e| store_err("quarantine partial worktree", e))?;
            }
            Ok(())
        })?;

        Ok(PreservedWorktreeArtifact {
            worktree_id: worktree.worktree_id.clone(),
            artifact_ref,
            tree_oid: cp.tree_oid,
            dirty_preserved: dirty,
            completeness,
            skipped_files: cp.skipped_files,
            status_fingerprint,
            fully_preserved,
            snapshot_ids,
        })
    }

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
        let (repo_root, wt_path, quarantined, owner_dispatch, base_commit, setup_digest): (
            String,
            String,
            i64,
            Option<String>,
            String,
            Option<String>,
        ) = service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT repo_root, worktree_path, quarantined, owner_dispatch_id, base_commit, setup_digest
                         FROM worktrees WHERE id = ?1",
                        [worktree_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,r.get(5)?)),
                    )
                    .map_err(|e| e.to_string())
            })
            .map_err(|_| {
                OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.worktreeNotFound")
            })?;
        if quarantined != 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeQuarantined",
            ));
        }
        if let Some(ref disp_id) = owner_dispatch {
            let disp_state: Option<String> = service
                .with_store(|s| {
                    s.conn
                        .query_row(
                            "SELECT state FROM dispatches WHERE id = ?1",
                            [disp_id],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| e.to_string())
                })
                .ok()
                .flatten();
            if matches!(
                disp_state.as_deref(),
                Some("starting" | "active" | "stopping")
            ) {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeStillOwned",
                ));
            }
        }
        let canon_repo = std::fs::canonicalize(&repo_root).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRepoRoot")
        })?;
        let wt = PathBuf::from(&wt_path);
        if wt == canon_repo {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.cannotRemoveSourceRepo",
            ));
        }

        if wt.exists() {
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
            let head =
                Self::run_safe_git(&wt, &["rev-parse", "--verify", "HEAD"]).map_err(|_| {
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
            if !ignored.is_empty()
                && !unchanged_ignored_copies(&wt, &canon_repo, setup_digest.as_deref(), &ignored)
                    .unwrap_or(false)
            {
                self.quarantine_worktree(service, worktree_id);
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeArtifactIncomplete",
                ));
            }
            let dirty = !status_bytes.is_empty();
            let ahead = head != base_commit;
            if dirty || ahead {
                let art: Option<(String, String, String, String, String)> = service
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT completeness, skipped_json, status_fingerprint, artifact_ref, tree_oid
                                 FROM worktree_artifacts WHERE worktree_id = ?1",
                                [worktree_id],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                            )
                            .optional()
                            .map_err(|e| e.to_string())
                    })
                    .unwrap_or(None);
                let Some((completeness, skipped_json, saved_fp, artifact_ref, saved_tree_oid)) =
                    art
                else {
                    self.quarantine_worktree(service, worktree_id);
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.worktreeArtifactsNotPreserved",
                    ));
                };
                let skipped: Vec<String> = serde_json::from_str(&skipped_json).unwrap_or_default();
                let ref_tree = Self::run_safe_git(
                    &canon_repo,
                    &["rev-parse", "--verify", &format!("{artifact_ref}^{{tree}}")],
                )
                .ok();
                if completeness != "complete" || !skipped.is_empty() {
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
                let (live_tree_oid, _, live_skipped) =
                    super::checkpoint_git::compute_live_worktree_tree_oid(&wt).map_err(|e| {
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
        }

        let repo_lock = self.lock_for_repo(&canon_repo);
        let _guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());
        // R3-02: Never fall back to blind `remove_dir_all` if `git worktree remove` fails!
        if wt.exists() {
            if let Err(err) = Self::run_safe_git(
                &canon_repo,
                &["worktree", "remove", "--force", "--", &wt_path],
            ) {
                self.quarantine_worktree(service, worktree_id);
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeRemoveFailed",
                )
                .with_details(json!({ "cause": err.details })));
            }
        }
        let _ = Self::run_safe_git(&canon_repo, &["worktree", "prune"]);
        Ok(())
    }

    fn quarantine_worktree(&self, service: &OrchestrationService, worktree_id: &str) {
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
#[path = "worktree_mgr_tests.rs"]
mod tests;

// Ignored files have no artifact. Only discard configured copies with identical source bytes.
fn unchanged_ignored_copies(
    wt: &Path,
    repo: &Path,
    digest: Option<&str>,
    ignored: &[u8],
) -> Option<bool> {
    use std::io::Read;
    let raw = std::fs::read_to_string(
        resolve_contained_path(wt, Path::new(".taomni/worktree.json"), true).ok()?,
    )
    .ok()?;
    let (config, hash) = parse_and_validate_worktree_config(&raw).ok()?;
    if digest? != hash {
        return Some(false);
    }
    for relative in super::checkpoint_git::parse_nul_paths(ignored).ok()? {
        if !config.copy_ignored.contains(&relative) {
            return Some(false);
        }
        let open = |root: &Path| {
            let file = resolve_contained_path(root, Path::new(&relative), true).ok()?;
            if !file.is_file() || root.join(&relative).is_symlink() {
                return None;
            }
            std::fs::File::open(file).ok()
        };
        let mut source = open(repo)?;
        let mut target = open(wt)?;
        if source.metadata().ok()?.len() != target.metadata().ok()?.len() {
            return Some(false);
        }
        let mut a = [0; 8192];
        let mut b = [0; 8192];
        loop {
            let n = source.read(&mut a).ok()?;
            if n == 0 {
                if target.read(&mut b).ok()? != 0 {
                    return Some(false);
                }
                break;
            }
            target.read_exact(&mut b[..n]).ok()?;
            if a[..n] != b[..n] {
                return Some(false);
            }
        }
    }
    Some(true)
}
