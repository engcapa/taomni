//! Real Git temporary-index checkpoints (T4) and multi-model isolated worktree racing (T5 / TASK-20b).
//!
//! - Captures checkpoints via `GIT_INDEX_FILE=<tmp>` + `git write-tree` + `refs/taomni/checkpoints/...`
//!   without ever touching the user's real `.git/index`.
//! - Skips oversized (>10 MiB) files, LFS pointers, and dirty submodules with `Partial` completeness.
//! - Defaults restore to a new isolated worktree; blocks in-place restore if partial or process active.
//! - Multi-model racing runs separate branches, worktrees, and budgets; human selects winner while
//!   explicitly preserving losing dirty worktrees.

use super::contract::{CreateTaskParams, ErrorCode, OrchestrationError};
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use super::worktree_mgr::{ProvisionedWorktree, WorktreeManager};
use super::worktrees::{CheckpointCompleteness, RestoreSafetyContext, evaluate_restore_safety};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RestoreMode {
    NewWorktree,
    InPlace,
}

pub const MAX_CHECKPOINT_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub const DEFAULT_CHECKPOINT_QUOTA: usize = 20;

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
pub struct RaceContestant {
    pub task_id: String,
    pub model_id: String,
    pub branch: String,
    pub worktree_path: PathBuf,
    pub budget_scope_key: String,
    pub budget_limit_nano: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedRace {
    pub race_id: String,
    pub run_id: String,
    pub contestants: Vec<RaceContestant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceSelectionReceipt {
    pub race_id: String,
    pub winner_task_id: String,
    pub preserved_losing_worktrees: Vec<String>,
}

fn git_with_index(
    repo_root: &Path,
    index_file: &Path,
    args: &[&str],
) -> Result<String, OrchestrationError> {
    let out = Command::new("git")
        .current_dir(repo_root)
        .env("GIT_INDEX_FILE", index_file)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.gitSpawnFailed",
            )
        })?;
    if !out.status.success() {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.checkpointGitFailed",
        )
        .with_details(json!({ "stderr": String::from_utf8_lossy(&out.stderr).trim() })));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn collect_worktree_files(
    root: &Path,
    cur: &Path,
    included: &mut Vec<String>,
    skipped: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if let Ok(rel) = path.strip_prefix(root) {
                skipped.push(format!("symlink:{}", rel.display()));
            }
            continue;
        }
        if meta.is_dir() {
            // Nested `.git` marks a submodule — mark partial and skip!
            if path.join(".git").exists() {
                if let Ok(rel) = path.strip_prefix(root) {
                    skipped.push(format!("submodule:{}", rel.display()));
                }
                continue;
            }
            collect_worktree_files(root, &path, included, skipped);
        } else if meta.is_file() {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            if meta.len() > MAX_CHECKPOINT_FILE_BYTES {
                skipped.push(format!("oversized:{rel_s}"));
                continue;
            }
            if let Ok(head) = std::fs::read(&path) {
                if head.starts_with(b"version https://git-lfs.github.com/spec/v1") {
                    skipped.push(format!("lfs:{rel_s}"));
                    continue;
                }
            }
            included.push(rel_s);
        }
    }
}

/// Capture an isolated Git checkpoint tree using a temporary `GIT_INDEX_FILE` (never alters `.git/index`!).
pub fn capture_git_checkpoint(
    repo_root: &Path,
    thread_id: &str,
    turn_id: &str,
    max_quota: usize,
) -> Result<CapturedCheckpoint, OrchestrationError> {
    let tmp_dir = tempfile::tempdir().map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.checkpointTmpFailed",
        )
    })?;
    let tmp_index = tmp_dir.path().join("temp.index");

    let mut included = Vec::new();
    let mut skipped = Vec::new();
    collect_worktree_files(repo_root, repo_root, &mut included, &mut skipped);
    included.sort();

    for rel in &included {
        let _ = git_with_index(repo_root, &tmp_index, &["update-index", "--add", "--", rel])?;
    }
    let tree_oid = git_with_index(repo_root, &tmp_index, &["write-tree"])?;
    let ref_name = format!("refs/taomni/checkpoints/{thread_id}/{turn_id}");
    WorktreeManager::run_safe_git(repo_root, &["update-ref", &ref_name, &tree_oid])?;

    // Enforce retention quota per thread by pruning oldest checkpoint refs.
    let prefix = format!("refs/taomni/checkpoints/{thread_id}/");
    let listed = WorktreeManager::run_safe_git(
        repo_root,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)",
            &prefix,
        ],
    )
    .unwrap_or_default();
    let mut refs: Vec<String> = listed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    let mut pruned_refs = Vec::new();
    let quota = max_quota.max(1);
    while refs.len() > quota {
        let old = refs.remove(0);
        if WorktreeManager::run_safe_git(repo_root, &["update-ref", "-d", &old]).is_ok() {
            pruned_refs.push(old);
        }
    }

    let completeness = if skipped.is_empty() {
        CheckpointCompleteness::Complete
    } else {
        CheckpointCompleteness::Partial
    };

    Ok(CapturedCheckpoint {
        ref_name,
        tree_oid,
        thread_id: thread_id.to_string(),
        turn_id: turn_id.to_string(),
        completeness,
        included_files: included.len(),
        skipped_files: skipped,
        pruned_refs,
    })
}

/// Restore a captured Git checkpoint tree safely (defaults to a fresh isolated directory/worktree;
/// blocks in-place restore on partial checkpoints or active processes).
pub fn restore_git_checkpoint(
    repo_root: &Path,
    tree_oid: &str,
    completeness: CheckpointCompleteness,
    mode: RestoreMode,
    has_active_process: bool,
    target_dir: &Path,
) -> Result<PathBuf, OrchestrationError> {
    if mode == RestoreMode::InPlace {
        let decision = evaluate_restore_safety(&RestoreSafetyContext {
            checkpoint_completeness: completeness,
            has_live_or_unverifiable_process: has_active_process,
            is_shared_checkout: false,
            has_uncommitted_user_edits: false,
            has_active_ancestor_or_child: false,
        });
        if !decision.allow_in_place {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.inPlaceRestoreBlocked",
            )
            .with_details(json!({ "blockers": decision.blockers })));
        }
    }
    std::fs::create_dir_all(target_dir).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.restoreDirFailed",
        )
    })?;
    let tmp_dir = tempfile::tempdir().map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.restoreTmpFailed",
        )
    })?;
    let tmp_index = tmp_dir.path().join("restore.index");
    git_with_index(repo_root, &tmp_index, &["read-tree", tree_oid])?;
    let prefix = format!("{}/", target_dir.to_string_lossy().trim_end_matches('/'));
    git_with_index(
        repo_root,
        &tmp_index,
        &["checkout-index", "-a", "-f", &format!("--prefix={prefix}")],
    )?;
    Ok(target_dir.to_path_buf())
}

/// Spawn a multi-model race where each contestant gets its own branch, worktree, and budget scope (T5 / TASK-20b).
pub fn create_multi_model_race(
    service: &OrchestrationService,
    worktrees: &WorktreeManager,
    worktree_base: &Path,
    repo_root: &Path,
    run_id: &str,
    base_ref: &str,
    objective: &str,
    models: &[&str],
    per_model_budget_nano: u128,
    now: i64,
) -> Result<CreatedRace, OrchestrationError> {
    if models.len() < 2 {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.raceNeedsMultipleModels",
        ));
    }
    let race_id = format!("race-{}", uuid::Uuid::new_v4().simple());
    let mut contestants = Vec::new();
    for (idx, model) in models.iter().enumerate() {
        let slug = model
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let branch = format!("race/{}/{}-{}", &race_id[5..11], idx + 1, slug);
        let budget_scope_key = format!("race:{race_id}:{slug}");
        let (task_id, _, _) = service.commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: run_id.to_string(),
                    title: format!("[Race {}] {objective}", model),
                    agent_id: (*model).to_string(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({
                        "raceId": race_id,
                        "modelId": model,
                        "budgetScopeKey": budget_scope_key,
                        "budgetLimitNano": per_model_budget_nano.to_string()
                    }),
                    requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                    branch: Some(branch.clone()),
                },
                now,
            )
        })?;
        let prov: ProvisionedWorktree = worktrees.provision_attempt(
            service,
            worktree_base,
            repo_root,
            base_ref,
            run_id,
            &task_id,
            &format!("race-disp-{}-{}", &race_id[5..11], idx + 1),
            &branch,
            None,
        )?;
        contestants.push(RaceContestant {
            task_id,
            model_id: (*model).to_string(),
            branch: prov.branch,
            worktree_path: prov.worktree_path,
            budget_scope_key,
            budget_limit_nano: per_model_budget_nano.to_string(),
        });
    }
    Ok(CreatedRace {
        race_id,
        run_id: run_id.to_string(),
        contestants,
    })
}

/// Human selects one race winner while explicitly preserving every losing dirty worktree (T5 / TASK-20b).
pub fn select_race_winner(
    store: &mut OrchestrationStore,
    race_id: &str,
    winner_task_id: &str,
    contestants: &[RaceContestant],
    now: i64,
) -> Result<RaceSelectionReceipt, OrchestrationError> {
    if !contestants.iter().any(|c| c.task_id == winner_task_id) {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.raceContestantNotFound",
        ));
    }
    let mut preserved = Vec::new();
    for c in contestants {
        if c.task_id != winner_task_id {
            // Explicitly preserve losing worktree on disk (never delete!).
            if c.worktree_path.exists() {
                preserved.push(c.worktree_path.to_string_lossy().into_owned());
            }
        }
    }
    let _ = store.append_event(
        None,
        race_id,
        1,
        "race.winner_selected",
        &json!({
            "raceId": race_id,
            "winnerTaskId": winner_task_id,
            "preservedLosingWorktrees": preserved
        }),
        now,
    );
    Ok(RaceSelectionReceipt {
        race_id: race_id.to_string(),
        winner_task_id: winner_task_id.to_string(),
        preserved_losing_worktrees: preserved,
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::orchestration::contract::CreateRunParams;

    #[test]
    fn temp_index_checkpoint_preserves_user_index_handles_partial_quota_and_safe_restore() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "QA"],
            vec!["config", "user.email", "qa@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&repo)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(repo.join("app.rs"), "fn main() {}\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "app.rs"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["commit", "-qm", "init"])
                .status()
                .unwrap()
                .success()
        );

        // Stage something in user's real index AND add an untracked file + LFS pointer.
        std::fs::write(repo.join("staged.txt"), "user-staged\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "staged.txt"])
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(repo.join("unstaged.txt"), "agent-edit-v1\n").unwrap();
        std::fs::write(
            repo.join("asset.bin"),
            "version https://git-lfs.github.com/spec/v1\noid sha256:000\nsize 100\n",
        )
        .unwrap();

        let real_index_before =
            WorktreeManager::run_safe_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();
        let cp1 = capture_git_checkpoint(&repo, "th-1", "turn-1", 2).unwrap();
        let cp2 = capture_git_checkpoint(&repo, "th-1", "turn-2", 2).unwrap();
        let cp3 = capture_git_checkpoint(&repo, "th-1", "turn-3", 2).unwrap();
        let real_index_after =
            WorktreeManager::run_safe_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();

        // User's real Git index is untouched!
        assert_eq!(real_index_before, "staged.txt");
        assert_eq!(real_index_after, "staged.txt");
        assert_eq!(cp1.completeness, CheckpointCompleteness::Partial);
        assert!(cp1.skipped_files.iter().any(|s| s.starts_with("lfs:")));
        assert_eq!(cp3.pruned_refs, vec!["refs/taomni/checkpoints/th-1/turn-1"]);
        assert_eq!(cp2.tree_oid, cp3.tree_oid);

        // In-place restore on Partial checkpoint is rejected; NewWorktree succeeds!
        let restore_dir = dir.path().join("restored-wt");
        assert_eq!(
            restore_git_checkpoint(
                &repo,
                &cp3.tree_oid,
                cp3.completeness,
                RestoreMode::InPlace,
                false,
                &restore_dir
            )
            .unwrap_err()
            .code,
            ErrorCode::Conflict
        );
        let out = restore_git_checkpoint(
            &repo,
            &cp3.tree_oid,
            cp3.completeness,
            RestoreMode::NewWorktree,
            false,
            &restore_dir,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("unstaged.txt")).unwrap(),
            "agent-edit-v1\n"
        );
    }

    #[test]
    fn three_model_race_uses_distinct_worktrees_budgets_and_preserves_losing_dirty_trees() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let wt_base = dir.path().join("wts");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "QA"],
            vec!["config", "user.email", "qa@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&repo)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(repo.join("lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "lib.rs"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["commit", "-qm", "init"])
                .status()
                .unwrap()
                .success()
        );

        let svc = OrchestrationService::open_in_memory("gen-race").unwrap();
        let (run_id, _) = svc
            .commit(|s| {
                s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: "Race fix".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    1_000,
                )
            })
            .unwrap();

        let mgr = WorktreeManager::default();
        let race = create_multi_model_race(
            &svc,
            &mgr,
            &wt_base,
            &repo,
            &run_id,
            "main",
            "Optimize cache",
            &["Claude Code", "Codex", "ACP · Gemini"],
            500_000_000,
            1_100,
        )
        .unwrap();
        assert_eq!(race.contestants.len(), 3);
        // Dirty losing contestant #2 worktree before picking #1 as winner.
        std::fs::write(
            race.contestants[1].worktree_path.join("draft.txt"),
            "keep-me",
        )
        .unwrap();
        let receipt = svc
            .commit(|s| {
                select_race_winner(
                    s,
                    &race.race_id,
                    &race.contestants[0].task_id,
                    &race.contestants,
                    1_200,
                )
            })
            .unwrap();
        assert_eq!(receipt.preserved_losing_worktrees.len(), 2);
        assert!(
            race.contestants[1]
                .worktree_path
                .join("draft.txt")
                .is_file()
        );
    }
}
