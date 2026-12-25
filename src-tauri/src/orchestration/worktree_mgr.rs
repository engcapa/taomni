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

    pub fn run_safe_git(cwd: &Path, args: &[&str]) -> Result<String, OrchestrationError> {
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
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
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
        Self::run_safe_git(
            &canon_repo,
            &[
                "worktree",
                "add",
                "--detach",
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
                        branch,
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
            branch: branch.to_string(),
            setup_config,
            copied_ignored,
        })
    }

    /// Clean up an isolated attempt worktree ONLY when OS exit is confirmed AND not quarantined (§7 / TASK-08).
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
        let (repo_root, wt_path, quarantined): (String, String, i64) = service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT repo_root, worktree_path, quarantined FROM worktrees WHERE id = ?1",
                        [worktree_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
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

        // Cleanup succeeds with confirmed exit proof; source repo stays untouched!
        let confirmed = ProcessExitProof {
            pid: Some(1),
            exit_code: Some(0),
            confirmed_exited: true,
            liveness: LivenessState::ExitedReclaimed,
        };
        mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed)
            .unwrap();
        assert!(!prov.worktree_path.exists());
        assert_eq!(
            std::fs::read_to_string(repo.join("app.txt")).unwrap(),
            "user-uncommitted-draft\n"
        );
    }
}
