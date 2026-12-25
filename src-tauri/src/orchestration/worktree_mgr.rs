//! Per-attempt isolated Git worktree provisioning, `.taomni/worktree.json` setup approval gate,
//! allowlisted ignored-file copying, and quarantine-safe cleanup (§7 / TASK-08).

use super::actor_io::ProcessExitProof;
use super::contract::{ErrorCode, OrchestrationError};
use super::controlled_exec::resolve_contained_path;
use super::scheduler::store_err;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::worktrees::{
    SetupApprovalBinding, WorktreeConfig, parse_and_validate_worktree_config, verify_setup_trust,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    /// linked worktree for `dispatch_id`, inspect `.taomni/worktree.json`, and record it in SQLite.
    /// Never modifies the user's source checkout or index; never executes setup without approval.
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
        // Create an explicit named attempt branch instead of detached HEAD (CR-06).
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

        // Inspect `.taomni/worktree.json` if present (O8).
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
                } else {
                    // Directory is created & recorded, but setup is NOT executed until approved.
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
    /// BEFORE worktree cleanup so settled tasks remain reviewable (CR-06).
    pub fn preserve_attempt_artifacts(
        &self,
        service: &OrchestrationService,
        worktree: &ProvisionedWorktree,
        task_id: &str,
        dispatch_id: &str,
        now: i64,
    ) -> Result<PreservedWorktreeArtifact, OrchestrationError> {
        let status = Self::run_safe_git_raw(
            &worktree.worktree_path,
            &["status", "--porcelain", "--untracked-files=all"],
        )
        .unwrap_or_default();
        let dirty = !status.trim().is_empty();

        // Always snapshot the worktree tree using a temporary index (never alters user's `.git/index`).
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

        // Capture durable review snapshots for changed regular files against `base_commit`.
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
        // Also include files changed in commits ahead of `base_commit`.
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
        service.commit(|s| {
            s.conn
                .execute(
                    "INSERT INTO worktree_artifacts
                     (worktree_id, task_id, dispatch_id, artifact_ref, tree_oid, dirty_preserved, snapshot_id, preserved_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(worktree_id) DO UPDATE SET
                       artifact_ref = excluded.artifact_ref,
                       tree_oid = excluded.tree_oid,
                       dirty_preserved = excluded.dirty_preserved,
                       snapshot_id = COALESCE(excluded.snapshot_id, worktree_artifacts.snapshot_id),
                       preserved_at_ms = excluded.preserved_at_ms",
                    params![
                        worktree.worktree_id,
                        task_id,
                        dispatch_id,
                        artifact_ref,
                        cp.tree_oid,
                        if dirty { 1 } else { 0 },
                        first_snap,
                        now
                    ],
                )
                .map_err(|e| store_err("record preserved worktree artifact", e))?;
            Ok(())
        })?;

        Ok(PreservedWorktreeArtifact {
            worktree_id: worktree.worktree_id.clone(),
            artifact_ref,
            tree_oid: cp.tree_oid,
            dirty_preserved: dirty,
            snapshot_ids,
        })
    }

    /// Clean up an isolated attempt worktree ONLY when OS exit is confirmed, not quarantined,
    /// owner dispatch is terminal, and any dirty/committed artifacts are durably preserved (CR-06 / TASK-08).
    /// Never removes or modifies the user's source checkout.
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
        // Verify owning dispatch is no longer live before tearing down its worktree.
        if let Some(ref disp_id) = owner_dispatch {
            let disp_state: Option<String> = service
                .with_store(|s| {
                    use rusqlite::OptionalExtension;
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
        // If uncommitted edits or new commits exist, refuse cleanup unless durably preserved (CR-06)!
        if wt.exists() {
            let dirty = !Self::run_safe_git(&wt, &["status", "--porcelain"])
                .unwrap_or_default()
                .trim()
                .is_empty();
            let head = Self::run_safe_git(&wt, &["rev-parse", "HEAD"]).unwrap_or_default();
            let ahead = !head.is_empty() && head != base_commit;
            if dirty || ahead {
                let preserved: bool = service
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT EXISTS(SELECT 1 FROM worktree_artifacts WHERE worktree_id = ?1)",
                                [worktree_id],
                                |r| r.get(0),
                            )
                            .map_err(|e| e.to_string())
                    })
                    .unwrap_or(false);
                if !preserved {
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.worktreeArtifactsNotPreserved",
                    ));
                }
            }
        }
        let repo_lock = self.lock_for_repo(&canon_repo);
        let _guard = repo_lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = Self::run_safe_git(
            &canon_repo,
            &["worktree", "remove", "--force", "--", &wt_path],
        );
        if wt.exists() {
            let _ = std::fs::remove_dir_all(&wt);
        }
        let _ = Self::run_safe_git(&canon_repo, &["worktree", "prune"]);
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::orchestration::adapters::LivenessState;
    use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};

    fn init_git_repo(dir: &Path) {
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "QA"],
            vec!["config", "user.email", "qa@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(dir.join("app.txt"), "v1\n").unwrap();
        std::fs::create_dir_all(dir.join(".taomni")).unwrap();
        std::fs::write(
            dir.join(".taomni/worktree.json"),
            r#"{"setup":[{"program":"echo","args":["hi"],"relativeCwd":"."}],"copyIgnored":["local.sample"]}"#,
        )
        .unwrap();
        std::fs::write(dir.join(".gitignore"), "local.sample\n").unwrap();
        std::fs::write(dir.join("local.sample"), "safe-config").unwrap();
        assert!(
            Command::new("git")
                .current_dir(dir)
                .args(["add", "app.txt", ".gitignore", ".taomni/worktree.json"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(dir)
                .args(["commit", "-qm", "init"])
                .status()
                .unwrap()
                .success()
        );
        // Leave dirty uncommitted edit in user repo to verify isolation!
        std::fs::write(dir.join("app.txt"), "user-uncommitted-draft\n").unwrap();
    }

    #[test]
    fn provision_isolated_worktree_enforces_setup_digest_and_safe_cleanup() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt_root = tmp.path().join("worktrees");
        std::fs::create_dir_all(&repo).unwrap();
        init_git_repo(&repo);

        let svc = OrchestrationService::open_in_memory("gen-wt").unwrap();
        let (run_id, task_id, disp_id) = svc
            .commit(|s| {
                let (r, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: "Worktree test".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                let (t, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: r.clone(),
                        title: "T1".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({}),
                        requested_scope: vec!["worktree:read".into()],
                        branch: Some("task/t1".into()),
                    },
                    now_ms(),
                )?;
                let c = s.claim_next(now_ms())?.unwrap();
                Ok((r, t, c.dispatch_id))
            })
            .unwrap();

        let mgr = WorktreeManager::default();
        // Wrong setup digest fails trust verification.
        let bad_binding = SetupApprovalBinding {
            repo_root: std::fs::canonicalize(&repo)
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            base_commit: "0000000000000000000000000000000000000000".into(),
            config_digest: "deadbeef".into(),
            environment_id: "local".into(),
        };
        assert_eq!(
            mgr.provision_attempt(
                &svc,
                &wt_root,
                &repo,
                "main",
                &run_id,
                &task_id,
                "d-bad",
                "b",
                Some(&bad_binding)
            )
            .unwrap_err()
            .code,
            ErrorCode::PreviewStale
        );

        let prov = mgr
            .provision_attempt(
                &svc, &wt_root, &repo, "main", &run_id, &task_id, &disp_id, "task/t1", None,
            )
            .unwrap();
        // Verify named attempt branch (CR-06: never detached HEAD).
        assert!(prov.branch.starts_with("taomni/"));
        let sym = WorktreeManager::run_safe_git(
            &prov.worktree_path,
            &["symbolic-ref", "--short", "HEAD"],
        )
        .unwrap();
        assert_eq!(sym, prov.branch);
        assert_eq!(
            std::fs::read_to_string(prov.worktree_path.join("app.txt")).unwrap(),
            "v1\n"
        );
        assert_eq!(
            std::fs::read_to_string(prov.worktree_path.join("local.sample")).unwrap(),
            "safe-config"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("app.txt")).unwrap(),
            "user-uncommitted-draft\n"
        );

        // Simulate uncommitted work produced by the worker inside the isolated worktree.
        std::fs::write(prov.worktree_path.join("app.txt"), "v1\nworker-change\n").unwrap();

        // Cleanup refused without confirmed exit proof.
        let unconfirmed = ProcessExitProof {
            pid: Some(1),
            exit_code: None,
            confirmed_exited: false,
            liveness: LivenessState::Unverifiable,
        };
        assert_eq!(
            mgr.safe_cleanup(&svc, &prov.worktree_id, &unconfirmed)
                .unwrap_err()
                .code,
            ErrorCode::Conflict
        );

        // Cleanup refused while owning dispatch is still live (CR-06).
        let confirmed = ProcessExitProof {
            pid: Some(1),
            exit_code: Some(0),
            confirmed_exited: true,
            liveness: LivenessState::ExitedReclaimed,
        };
        assert_eq!(
            mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed)
                .unwrap_err()
                .message_key,
            "orch.error.worktreeStillOwned"
        );

        // Mark dispatch settled, then verify dirty worktree is STILL refused cleanup until preserved!
        svc.commit(|s| {
            s.conn
                .execute(
                    "UPDATE dispatches SET state = 'settled', slot_held = 0 WHERE id = ?1",
                    [&disp_id],
                )
                .map_err(|e| store_err("settle test disp", e))?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed)
                .unwrap_err()
                .message_key,
            "orch.error.worktreeArtifactsNotPreserved"
        );

        // Preserve uncommitted artifacts & Git diffs, then verify safe cleanup succeeds while
        // the diff snapshot & immutable Git ref remain reviewable and source repo stays untouched!
        let preserved = mgr
            .preserve_attempt_artifacts(&svc, &prov, &task_id, &disp_id, now_ms())
            .unwrap();
        assert!(preserved.dirty_preserved);
        assert!(!preserved.snapshot_ids.is_empty());
        let saved_tree = WorktreeManager::run_safe_git(
            &repo,
            &["rev-parse", "--verify", &preserved.artifact_ref],
        )
        .unwrap();
        assert_eq!(saved_tree, preserved.tree_oid);

        mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed)
            .unwrap();
        assert!(!prov.worktree_path.exists());
        assert_eq!(
            std::fs::read_to_string(repo.join("app.txt")).unwrap(),
            "user-uncommitted-draft\n"
        );
    }
}
