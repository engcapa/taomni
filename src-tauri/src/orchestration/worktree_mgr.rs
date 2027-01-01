//! Per-attempt isolated Git worktree provisioning, `.taomni/worktree.json` setup approval gate,
//! allowlisted ignored-file copying, integrity-verified artifact preservation, and quarantine-safe
//! cleanup (§7 / TASK-08, CR-06, R3-02).

use super::actor_io::ProcessExitProof;
use super::contract::{ErrorCode, OrchestrationError};
#[path = "worktree_inputs/mod.rs"]
pub(crate) mod inputs;
use super::scheduler::store_err;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::worktrees::{
    CheckpointCompleteness, SetupApprovalBinding, WorktreeConfig,
    parse_and_validate_worktree_config, verify_setup_trust,
};
use rusqlite::params;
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

    pub(super) fn git_command(cwd: &Path) -> Command {
        let mut git = Command::new("git");
        git.env_clear()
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
            ]);
        git
    }

    pub fn run_safe_git_bytes(cwd: &Path, args: &[&str]) -> Result<Vec<u8>, OrchestrationError> {
        let mut command = Self::git_command(cwd);
        // Status is an observation. Do not let Git refresh or replace
        // a user's real index during preservation or cleanup.
        if args.first() == Some(&"status") {
            command.env("GIT_OPTIONAL_LOCKS", "0");
        }
        let out = command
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

        // Configuration is descriptive. Copying a source file is a
        // distinct, one-attempt decision at managed launch, never part of
        // creating a worktree or validating a setup digest.
        // Once Git has created the checkout, keep its ownership record
        // even if the checkout configuration or approval is invalid.
        let inspected = inputs::configuration(&wt_dir).and_then(|config| {
            if let Some(binding) = approved_setup {
                let (_, digest) = config.as_ref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::PreviewStale,
                        false,
                        "orch.error.setupTrustMismatch",
                    )
                })?;
                verify_setup_trust(binding, &repo_str, &base_commit, digest, "local")?;
            }
            Ok(config)
        });
        let copied_ignored = Vec::new();
        let wt_id = format!("wt-{dispatch_id}");
        let setup_digest = inspected
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map(|(_, d)| d);
        service.commit(|store| {
            store
                .conn
                .execute(
                    "INSERT INTO worktrees
                     (id, run_id, task_id, repo_root, worktree_path, branch, base_commit,
                      owner_dispatch_id, setup_digest, quarantined, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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
                        inspected.is_err(),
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
            setup_config: inspected?,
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
        let repo_lock = self.lock_for_repo(&worktree.repo_root);
        let _guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());
        // R4-05: Lossless NUL-delimited status and pre-capture fingerprint BEFORE tree capture!
        let status_bytes = Self::run_safe_git_bytes(
            &worktree.worktree_path,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )?;
        // DIRC v3 can hide tracked changes from porcelain. Request the
        // normal complete publication and its independent staging witness
        // even when status is empty. Lack of a header never grants cleanup.
        #[cfg(unix)]
        let extra = super::git_branch_read::retained::IndexGuard::inspect(
            &worktree.repo_root,
            &worktree.worktree_path,
        )
        .is_ok_and(|guard| guard.hold());
        #[cfg(not(unix))]
        let extra = false;
        let dirty = !status_bytes.is_empty() || extra;
        let pre_fp = compute_worktree_content_fingerprint(&worktree.worktree_path);

        #[cfg(unix)]
        let index_before = if dirty {
            super::artifact_retirement::staging::Capture::start(
                service,
                worktree,
                task_id,
                dispatch_id,
            )
        } else {
            None
        };

        // Build the tree once. Attempt artifacts must never consume the
        // user's checkpoint quota or prune a similarly named thread.
        let cp =
            super::checkpoint_git::prepare_tree(&worktree.worktree_path, task_id, dispatch_id)?;
        let (artifact_ref, publication) = super::checkpoint_publication::publish_artifact(
            &worktree.repo_root,
            task_id,
            dispatch_id,
            &cp.tree_oid,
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
                let snap = super::diff_review::capture_git_diff_snapshot(
                    s,
                    task_id,
                    &worktree.worktree_path,
                    &worktree.base_commit,
                    &rel,
                    None,
                    now,
                )?;
                if fully_preserved {
                    s.preserve_review_anchors(&snap, now)?;
                }
                Ok(snap)
            }) {
                snapshot_ids.push(snap.snapshot_id);
            }
        }

        // The real linked index is separate from prepare_tree's
        // temporary index. Record only stable, supported evidence.
        #[cfg(unix)]
        let index = index_before.filter(|_| fully_preserved).and_then(|before| {
            before.matched(
                service,
                worktree,
                task_id,
                dispatch_id,
                &artifact_ref,
                &cp.tree_oid,
            )
        });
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
            if fully_preserved {
                publication.record(s, &worktree.worktree_id, now)?;
                #[cfg(unix)]
                if let Some(capture) = &index {
                    capture.record(service, s, &worktree.worktree_id, now)?;
                }
            } else {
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
}
#[path = "worktree_cleanup.rs"]
mod cleanup;
pub(super) use cleanup::verify_linked_checkout;

#[cfg(all(test, target_os = "linux"))]
#[path = "worktree_mgr_tests.rs"]
mod tests;
