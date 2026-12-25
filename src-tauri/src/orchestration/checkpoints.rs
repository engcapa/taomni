//! Real Git temporary-index checkpoints (T4) and multi-model isolated worktree racing (T5 / TASK-20b, CR-04, CR-20).
//!
//! - Initializes temporary `GIT_INDEX_FILE` from `HEAD` tree (when present) so skipped oversized/LFS/submodule
//!   files preserve their baseline tree object instead of appearing deleted (CR-04).
//! - Persists authoritative checkpoint metadata in SQLite `checkpoints`; restore NEVER trusts client
//!   `completeness` or `hasActiveProcess` flags (CR-04).
//! - Default restore (`NewWorktree`) allocates a fresh non-existing managed directory (never overwrites existing dirs).
//! - In-place restore requires preview hash confirmation AND passes ALL Core-verified safety flags
//!   (completeness, active/unverifiable processes, shared checkout, uncommitted user edits, active ancestors/children).

use super::contract::{CreateTaskParams, ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use super::worktree_mgr::{ProvisionedWorktree, WorktreeManager};
use super::worktrees::{CheckpointCompleteness, RestoreSafetyContext, evaluate_restore_safety};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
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

pub fn compute_in_place_restore_preview_hash(
    repo_root: &Path,
    tree_oid: &str,
    target_dir: &Path,
) -> String {
    let mut h = Sha256::new();
    h.update(repo_root.to_string_lossy().as_bytes());
    h.update(b"|");
    h.update(tree_oid.as_bytes());
    h.update(b"|");
    h.update(target_dir.to_string_lossy().as_bytes());
    hex::encode(h.finalize())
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

/// Capture an isolated Git checkpoint tree using a temporary `GIT_INDEX_FILE` initialized from
/// `HEAD` tree (when present) so skipped tracked files retain their baseline tree object rather
/// than looking deleted (CR-04). Never alters the user's real `.git/index`.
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

    // Initialize temporary index from baseline HEAD tree if HEAD exists (CR-04).
    let has_head =
        WorktreeManager::run_safe_git(repo_root, &["rev-parse", "--verify", "HEAD^{tree}"]).is_ok();
    if has_head {
        git_with_index(repo_root, &tmp_index, &["read-tree", "HEAD"])?;
        // Remove tracked files that were genuinely deleted from disk (leaving skipped files intact!).
        if let Ok(deleted) = WorktreeManager::run_safe_git(repo_root, &["ls-files", "--deleted"]) {
            for rel in deleted.lines().map(str::trim).filter(|s| !s.is_empty()) {
                if !repo_root.join(rel).exists() {
                    let _ = git_with_index(
                        repo_root,
                        &tmp_index,
                        &["update-index", "--force-remove", "--", rel],
                    );
                }
            }
        }
    }

    let mut included = Vec::new();
    let mut skipped = Vec::new();
    collect_worktree_files(repo_root, repo_root, &mut included, &mut skipped);
    included.sort();

    // Respect `.gitignore` for untracked files while keeping tracked files included.
    for rel in &included {
        let is_ignored =
            WorktreeManager::run_safe_git(repo_root, &["check-ignore", "-q", "--", rel]).is_ok();
        let is_tracked = has_head
            && WorktreeManager::run_safe_git(
                repo_root,
                &["ls-files", "--error-unmatch", "--", rel],
            )
            .is_ok();
        if is_ignored && !is_tracked {
            continue;
        }
        let _ = git_with_index(repo_root, &tmp_index, &["update-index", "--add", "--", rel])?;
    }
    let tree_oid = git_with_index(repo_root, &tmp_index, &["write-tree"])?;
    let ref_name = format!("refs/taomni/checkpoints/{thread_id}/{turn_id}");
    WorktreeManager::run_safe_git(repo_root, &["update-ref", &ref_name, &tree_oid])?;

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

impl OrchestrationStore {
    /// Persist authoritative checkpoint metadata into SQLite so restore never trusts client claims (CR-04).
    pub fn record_checkpoint(
        &mut self,
        repo_root: &Path,
        cp: &CapturedCheckpoint,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let canon = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        let comp_str = match cp.completeness {
            CheckpointCompleteness::Complete => "complete",
            CheckpointCompleteness::Partial => "partial",
            CheckpointCompleteness::Inconsistent => "inconsistent",
            CheckpointCompleteness::Unavailable => "unavailable",
        };
        let skipped_json = serde_json::to_string(&cp.skipped_files).unwrap_or_else(|_| "[]".into());
        self.conn
            .execute(
                "INSERT INTO checkpoints
                 (ref_name, tree_oid, repo_root, thread_id, turn_id, completeness, skipped_json, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(ref_name) DO UPDATE SET
                   tree_oid = excluded.tree_oid,
                   completeness = excluded.completeness,
                   skipped_json = excluded.skipped_json,
                   created_at = excluded.created_at",
                params![
                    cp.ref_name,
                    cp.tree_oid,
                    canon.to_string_lossy(),
                    cp.thread_id,
                    cp.turn_id,
                    comp_str,
                    skipped_json,
                    now
                ],
            )
            .map_err(|e| store_err("record checkpoint", e))?;
        Ok(())
    }

    /// Core-verified checkpoint restore (CR-04):
    /// - Looks up authoritative `completeness` from SQLite `checkpoints` (never trusts client input).
    /// - Queries SQLite `dispatches` & `worktrees` for real active/unverifiable processes or children.
    /// - Checks real `git status --porcelain` for uncommitted user edits and shared checkout conflicts.
    /// - Default (`NewWorktree`) allocates a brand-new empty directory and refuses to overwrite non-empty targets.
    /// - `InPlace` requires exact `confirmed_preview_hash` and zero safety blockers.
    pub fn restore_git_checkpoint_verified(
        &self,
        repo_root: &Path,
        tree_oid: &str,
        mode: RestoreMode,
        requested_target_dir: Option<&Path>,
        confirmed_preview_hash: Option<&str>,
        managed_restore_base: &Path,
    ) -> Result<PathBuf, OrchestrationError> {
        let canon_repo = std::fs::canonicalize(repo_root).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRepoRoot")
        })?;
        let canon_repo_str = canon_repo.to_string_lossy().into_owned();

        // 1. Authoritative completeness lookup from SQLite `checkpoints` (CR-04).
        let stored_comp: Option<String> = self
            .conn
            .query_row(
                "SELECT completeness FROM checkpoints WHERE tree_oid = ?1 ORDER BY created_at DESC LIMIT 1",
                [tree_oid],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup checkpoint completeness", e))?;
        let completeness = match stored_comp.as_deref() {
            Some("complete") => CheckpointCompleteness::Complete,
            Some("partial") => CheckpointCompleteness::Partial,
            Some("inconsistent") => CheckpointCompleteness::Inconsistent,
            _ => CheckpointCompleteness::Unavailable,
        };

        // 2. Authoritative live/unverifiable process & ancestor/child check in SQLite (CR-04).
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
                [&canon_repo_str],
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
                [&canon_repo_str],
                |r| r.get(0),
            )
            .unwrap_or(false);

        match mode {
            RestoreMode::NewWorktree => {
                let target_dir = if let Some(req_dir) = requested_target_dir {
                    // Never allow NewWorktree restore to overwrite an existing non-empty directory (CR-04)!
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
                    managed_restore_base.join(format!(
                        "restore-{}-{}",
                        &tree_oid[..tree_oid.len().min(8)],
                        uuid::Uuid::new_v4().simple()
                    ))
                };
                checkout_tree_into_dir(&canon_repo, tree_oid, &target_dir)?;
                Ok(target_dir)
            }
            RestoreMode::InPlace => {
                let target_dir = requested_target_dir.unwrap_or(&canon_repo);
                let canon_target =
                    std::fs::canonicalize(target_dir).unwrap_or_else(|_| target_dir.to_path_buf());
                let expected_hash =
                    compute_in_place_restore_preview_hash(&canon_repo, tree_oid, &canon_target);
                if confirmed_preview_hash != Some(expected_hash.as_str()) {
                    return Err(OrchestrationError::new(
                        ErrorCode::PreviewStale,
                        false,
                        "orch.error.restorePreviewRequired",
                    )
                    .with_details(json!({ "expectedPreviewHash": expected_hash })));
                }

                // Real dirty check on target checkout (CR-04).
                let has_uncommitted_user_edits = if canon_target.join(".git").exists() {
                    !WorktreeManager::run_safe_git(&canon_target, &["status", "--porcelain"])
                        .unwrap_or_default()
                        .trim()
                        .is_empty()
                } else {
                    false
                };
                // Shared checkout check: main repo root or multiple worktrees sharing this path.
                let is_shared_checkout = canon_target == canon_repo
                    && self
                        .conn
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM worktrees WHERE repo_root = ?1 AND quarantined = 0)",
                            [&canon_repo_str],
                            |r| r.get::<_, bool>(0),
                        )
                        .unwrap_or(false);

                let decision = evaluate_restore_safety(&RestoreSafetyContext {
                    checkpoint_completeness: completeness,
                    has_live_or_unverifiable_process: has_live_process,
                    is_shared_checkout,
                    has_uncommitted_user_edits,
                    has_active_ancestor_or_child,
                });
                if !decision.allow_in_place {
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.inPlaceRestoreBlocked",
                    )
                    .with_details(json!({ "blockers": decision.blockers })));
                }
                checkout_tree_into_dir(&canon_repo, tree_oid, &canon_target)?;
                Ok(canon_target)
            }
        }
    }
}

fn checkout_tree_into_dir(
    repo_root: &Path,
    tree_oid: &str,
    target_dir: &Path,
) -> Result<(), OrchestrationError> {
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
    Ok(())
}

/// Spawn a multi-model race where each contestant gets its own branch, worktree, and budget scope (T5 / TASK-20b, CR-20).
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
            s.set_budget_policy(&budget_scope_key, per_model_budget_nano, None, now)?;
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
    let contestants_json = serde_json::to_string(&contestants).unwrap_or_else(|_| "[]".into());
    service.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO races (race_id, run_id, objective, winner_task_id, contestants_json, created_at, settled_at)
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, NULL)",
                params![race_id, run_id, objective, contestants_json, now],
            )
            .map_err(|e| store_err("persist race", e))?;
        Ok(())
    })?;
    Ok(CreatedRace {
        race_id,
        run_id: run_id.to_string(),
        contestants,
    })
}

/// Store-level multi-model race creation invoked directly from `race.create` wire dispatch (CR-20).
#[allow(clippy::too_many_arguments)]
pub fn create_multi_model_race_in_store(
    store: &mut OrchestrationStore,
    worktree_base: &Path,
    repo_root: &Path,
    run_id: &str,
    base_ref: &str,
    objective: &str,
    models: &[String],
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
    std::fs::create_dir_all(worktree_base).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.worktreeBaseCreate",
        )
    })?;
    let base_commit = WorktreeManager::run_safe_git(repo_root, &["rev-parse", base_ref])?;
    let race_id = format!("race-{}", uuid::Uuid::new_v4().simple());
    let mut contestants = Vec::new();
    for (idx, model) in models.iter().enumerate() {
        let slug = model
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let branch = format!("race/{}/{}-{}", &race_id[5..11], idx + 1, slug);
        let budget_scope_key = format!("race:{race_id}:{slug}");
        store.set_budget_policy(&budget_scope_key, per_model_budget_nano, None, now)?;
        let (task_id, _, _) = store.create_task(
            &CreateTaskParams {
                run_id: run_id.to_string(),
                title: format!("[Race {}] {objective}", model),
                agent_id: model.clone(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({
                    "raceId": race_id,
                    "modelId": model,
                    "budgetScopeKey": budget_scope_key,
                    "budgetLimitNano": per_model_budget_nano.to_string(),
                    "planOnly": true
                }),
                requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                branch: Some(branch.clone()),
            },
            now,
        )?;
        let wt_id = format!("wt-race-{}-{}", &race_id[5..11], idx + 1);
        let wt_path = worktree_base.join(&wt_id);
        let wt_str = wt_path.to_string_lossy().into_owned();
        WorktreeManager::run_safe_git(
            repo_root,
            &["worktree", "add", "-b", &branch, &wt_str, &base_commit],
        )?;
        store
            .conn
            .execute(
                "INSERT INTO worktrees
                 (id, run_id, task_id, repo_root, worktree_path, branch, base_commit, owner_dispatch_id, setup_digest, quarantined, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,NULL,NULL,0,?8)",
                params![
                    wt_id,
                    run_id,
                    task_id,
                    repo_root.to_string_lossy().as_ref(),
                    wt_str,
                    branch,
                    base_commit,
                    now
                ],
            )
            .map_err(|e| store_err("insert race worktree", e))?;
        contestants.push(RaceContestant {
            task_id,
            model_id: model.clone(),
            branch,
            worktree_path: wt_path,
            budget_scope_key,
            budget_limit_nano: per_model_budget_nano.to_string(),
        });
    }
    let contestants_json = serde_json::to_string(&contestants).unwrap_or_else(|_| "[]".into());
    store
        .conn
        .execute(
            "INSERT INTO races (race_id, run_id, objective, winner_task_id, contestants_json, created_at, settled_at)
             VALUES (?1, ?2, ?3, NULL, ?4, ?5, NULL)",
            params![race_id, run_id, objective, contestants_json, now],
        )
        .map_err(|e| store_err("persist race", e))?;
    let _ = store.append_event(
        Some(run_id),
        &race_id,
        1,
        "race.created",
        &json!({ "raceId": race_id, "contestantCount": contestants.len() }),
        now,
    );
    Ok(CreatedRace {
        race_id,
        run_id: run_id.to_string(),
        contestants,
    })
}

/// Load a persisted race's contestants from SQLite so `race.select` operates on durable host state.
pub fn load_race_contestants(
    store: &OrchestrationStore,
    race_id: &str,
) -> Result<Vec<RaceContestant>, OrchestrationError> {
    let raw: Option<String> = store
        .conn
        .query_row(
            "SELECT contestants_json FROM races WHERE race_id = ?1",
            [race_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| store_err("load race", e))?;
    let Some(json_str) = raw else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.raceNotFound",
        ));
    };
    serde_json::from_str(&json_str).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.raceCorrupt",
        )
    })
}

/// Human selects one race winner while explicitly preserving every losing dirty worktree (T5 / TASK-20b, CR-20).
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
        if c.task_id != winner_task_id && c.worktree_path.exists() {
            preserved.push(c.worktree_path.to_string_lossy().into_owned());
        }
    }
    let _ = store.conn.execute(
        "UPDATE races SET winner_task_id = ?2, settled_at = ?3 WHERE race_id = ?1",
        params![race_id, winner_task_id, now],
    );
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
#[path = "checkpoints_tests.rs"]
mod tests;
