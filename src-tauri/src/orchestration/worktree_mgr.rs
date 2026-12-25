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
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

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

/// Compute a deterministic content fingerprint of a Git worktree covering HEAD, exact porcelain
/// status, and every non-ignored regular file's relative path, length, and SHA-256 bytes (R3-02).
/// Fails immediately if Git status fails or any non-ignored file/dir is unreadable.
pub fn compute_worktree_content_fingerprint(wt: &Path) -> Result<String, OrchestrationError> {
    let head = WorktreeManager::run_safe_git(wt, &["rev-parse", "--verify", "HEAD"])?;
    let status =
        WorktreeManager::run_safe_git_raw(wt, &["status", "--porcelain", "--untracked-files=all"])?;
    let mut entries = Vec::<(String, u64, String)>::new();
    collect_fingerprint_entries(wt, wt, &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    hasher.update(head.as_bytes());
    hasher.update(b"\0");
    hasher.update(status.as_bytes());
    hasher.update(b"\0");
    for (rel, len, digest) in entries {
        hasher.update(rel.as_bytes());
        hasher.update(b":");
        hasher.update(len.to_le_bytes());
        hasher.update(b":");
        hasher.update(digest.as_bytes());
        hasher.update(b"\n");
    }
    Ok(hex::encode(hasher.finalize()))
}

fn collect_fingerprint_entries(
    root: &Path,
    cur: &Path,
    out: &mut Vec<(String, u64, String)>,
) -> Result<(), OrchestrationError> {
    let read_dir = std::fs::read_dir(cur).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.worktreeUnreadableFile",
        )
    })?;
    for entry_res in read_dir {
        let entry = entry_res.map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeUnreadableFile",
            )
        })?;
        let path = entry.path();
        if entry.file_name() == ".git" {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeUnreadableFile",
                )
            })?
            .to_string_lossy()
            .replace('\\', "/");
        let meta = std::fs::symlink_metadata(&path).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeUnreadableFile",
            )
        })?;
        if meta.file_type().is_symlink() {
            let link_target = std::fs::read_link(&path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push((
                rel,
                0,
                format!(
                    "symlink:{}",
                    hex::encode(Sha256::digest(link_target.as_bytes()))
                ),
            ));
            continue;
        }
        if meta.is_dir() {
            if path.join(".git").exists() {
                out.push((rel, 0, "submodule".into()));
                continue;
            }
            collect_fingerprint_entries(root, &path, out)?;
        } else if meta.is_file() {
            // Skip untracked ignored files so build caches don't spuriously drift fingerprints.
            let ignored =
                WorktreeManager::run_safe_git(root, &["check-ignore", "-q", "--", &rel]).is_ok();
            if ignored {
                let tracked = WorktreeManager::run_safe_git(
                    root,
                    &["ls-tree", "--name-only", "HEAD", "--", &rel],
                )
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
                if !tracked {
                    continue;
                }
            }
            let bytes = std::fs::read(&path).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeUnreadableFile",
                )
            })?;
            out.push((rel, meta.len(), hex::encode(Sha256::digest(&bytes))));
        }
    }
    Ok(())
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

    pub fn run_safe_git_raw(cwd: &Path, args: &[&str]) -> Result<String, OrchestrationError> {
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
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn run_safe_git(cwd: &Path, args: &[&str]) -> Result<String, OrchestrationError> {
        Ok(Self::run_safe_git_raw(cwd, args)?.trim().to_string())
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
        let wt_str = wt_dir.to_string_lossy().into_owned();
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
                    verify_setup_trust(
                        binding,
                        &canon_repo.to_string_lossy(),
                        &base_commit,
                        &digest,
                        "local",
                    )?;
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
                        canon_repo.to_string_lossy(),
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
    /// BEFORE cleanup, recording completeness, skipped files, and content fingerprint (R3-02 / CR-06).
    pub fn preserve_attempt_artifacts(
        &self,
        service: &OrchestrationService,
        worktree: &ProvisionedWorktree,
        task_id: &str,
        dispatch_id: &str,
        now: i64,
    ) -> Result<PreservedWorktreeArtifact, OrchestrationError> {
        // Never ignore git status failures (R3-02)!
        let status = Self::run_safe_git_raw(
            &worktree.worktree_path,
            &["status", "--porcelain", "--untracked-files=all"],
        )?;
        let dirty = !status.trim().is_empty();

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

        // Compute content fingerprint; if unreadable files prevent fingerprinting, preserve as Partial.
        let (status_fingerprint, fp_complete) =
            match compute_worktree_content_fingerprint(&worktree.worktree_path) {
                Ok(fp) => (fp, true),
                Err(_) => (String::new(), false),
            };
        let completeness = if fp_complete && cp.completeness == CheckpointCompleteness::Complete {
            CheckpointCompleteness::Complete
        } else {
            CheckpointCompleteness::Partial
        };
        let fully_preserved =
            completeness == CheckpointCompleteness::Complete && cp.skipped_files.is_empty();

        let mut changed_files = Vec::new();
        for line in status.lines() {
            if line.len() < 4 {
                continue;
            }
            let raw_path = line[3..].trim().trim_matches('"');
            let path = raw_path
                .rsplit_once(" -> ")
                .map(|(_, new_p)| new_p)
                .unwrap_or(raw_path);
            if !path.is_empty() && worktree.worktree_path.join(path).is_file() {
                changed_files.push(path.to_string());
            }
        }
        if let Ok(diff_names) = Self::run_safe_git(
            &worktree.worktree_path,
            &["diff", "--name-only", &worktree.base_commit, "HEAD"],
        ) {
            for f in diff_names.lines().map(str::trim).filter(|s| !s.is_empty()) {
                if !changed_files.iter().any(|x| x == f) && worktree.worktree_path.join(f).is_file()
                {
                    changed_files.push(f.to_string());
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
        let (repo_root, wt_path, quarantined, owner_dispatch, base_commit): (
            String,
            String,
            i64,
            Option<String>,
            String,
        ) = service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT repo_root, worktree_path, quarantined, owner_dispatch_id, base_commit
                         FROM worktrees WHERE id = ?1",
                        [worktree_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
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
            // R3-02: Status, HEAD, and readability failures ALWAYS block auto-deletion and preserve directory!
            let status =
                Self::run_safe_git_raw(&wt, &["status", "--porcelain", "--untracked-files=all"])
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
            let dirty = !status.trim().is_empty();
            let ahead = head != base_commit;
            if dirty || ahead {
                let art: Option<(String, String, String, String)> = service
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT completeness, skipped_json, status_fingerprint, artifact_ref
                                 FROM worktree_artifacts WHERE worktree_id = ?1",
                                [worktree_id],
                                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                            )
                            .optional()
                            .map_err(|e| e.to_string())
                    })
                    .unwrap_or(None);
                let Some((completeness, skipped_json, saved_fp, artifact_ref)) = art else {
                    self.quarantine_worktree(service, worktree_id);
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.worktreeArtifactsNotPreserved",
                    ));
                };
                let skipped: Vec<String> = serde_json::from_str(&skipped_json).unwrap_or_default();
                let ref_exists =
                    Self::run_safe_git(&canon_repo, &["rev-parse", "--verify", &artifact_ref])
                        .is_ok();
                if completeness != "complete" || !skipped.is_empty() || !ref_exists {
                    self.quarantine_worktree(service, worktree_id);
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.worktreeArtifactIncomplete",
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
