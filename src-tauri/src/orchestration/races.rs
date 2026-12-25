//! Multi-model isolated worktree racing with verified completion winner selection (T5 / R3-01, CR-20).

use super::contract::{CreateTaskParams, ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use super::supervisor_actors::resolve_provider_model;
use super::worktree_mgr::{ProvisionedWorktree, WorktreeManager};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceContestant {
    pub task_id: String,
    #[serde(default)]
    pub provider_instance: String,
    pub model_id: String,
    pub branch: String,
    pub worktree_path: PathBuf,
    pub budget_scope_key: String,
    pub budget_limit_nano: String,
}

fn rollback_created_race_git(canon_repo: &Path, created: &[(PathBuf, String)]) {
    // R4-10: Roll back ONLY newly created worktrees & branches from THIS failed call in reverse order,
    // leaving all pre-existing worktrees & branches 100% untouched!
    for (wt_path, branch) in created.iter().rev() {
        let wt_str = wt_path.to_string_lossy().into_owned();
        let _ =
            WorktreeManager::run_safe_git(canon_repo, &["worktree", "remove", "--force", &wt_str]);
        if wt_path.exists() {
            let _ = std::fs::remove_dir_all(wt_path);
        }
        let _ = WorktreeManager::run_safe_git(canon_repo, &["branch", "-D", branch]);
    }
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
    pub winner_dispatch_id: String,
    pub preserved_losing_worktrees: Vec<String>,
}

/// Spawn a multi-model race where each contestant gets its own claimable task, isolated branch,
/// worktree, and budget scope (T5 / TASK-20b / R3-01).
#[allow(clippy::too_many_arguments)]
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
    // R4-10: Pre-validate every contestant via explicit provider/model resolver BEFORE side effects!
    let mut resolved_models = Vec::with_capacity(models.len());
    for model in models {
        resolved_models.push((*model, resolve_provider_model(model, None)?));
    }
    let race_id = format!("race-{}", uuid::Uuid::new_v4().simple());
    let mut contestants = Vec::new();
    let mut created_git: Vec<(PathBuf, String)> = Vec::new();
    for (idx, (model, resolved)) in resolved_models.into_iter().enumerate() {
        let actual_model = resolved.model.unwrap_or_else(|| model.to_string());
        let slug = actual_model
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let branch = format!("race/{}/{}-{}", &race_id[5..11], idx + 1, slug);
        let budget_scope_key = format!("race:{race_id}:{}-{slug}", idx + 1);
        let est_turn_nano = per_model_budget_nano.min(100_000_000).max(1);
        let (task_id, _, _) = match service.commit(|s| {
            s.set_budget_policy(&budget_scope_key, per_model_budget_nano, None, now)?;
            s.create_task(
                &CreateTaskParams {
                    run_id: run_id.to_string(),
                    title: format!("[Race {}] {objective}", actual_model),
                    agent_id: resolved.provider_instance.to_string(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({
                        "raceId": race_id,
                        "providerInstance": resolved.provider_instance,
                        "modelId": actual_model,
                        "objective": objective,
                        "budgetScopeKey": budget_scope_key,
                        "budgetLimitNano": per_model_budget_nano.to_string(),
                        "estimatedTurnNano": est_turn_nano.to_string(),
                        "planOnly": false
                    }),
                    requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                    branch: Some(branch.clone()),
                },
                now,
            )
        }) {
            Ok(v) => v,
            Err(err) => {
                rollback_created_race_git(repo_root, &created_git);
                return Err(err);
            }
        };
        let prov: ProvisionedWorktree = match worktrees.provision_attempt(
            service,
            worktree_base,
            repo_root,
            base_ref,
            run_id,
            &task_id,
            &format!("race-disp-{}-{}", &race_id[5..11], idx + 1),
            &branch,
            None,
        ) {
            Ok(p) => p,
            Err(err) => {
                rollback_created_race_git(repo_root, &created_git);
                return Err(err);
            }
        };
        created_git.push((prov.worktree_path.clone(), prov.branch.clone()));
        // Leave pre-provisioned race worktree unowned until supervisor claims the task.
        let _ = service.commit(|s| {
            s.conn
                .execute(
                    "UPDATE worktrees SET owner_dispatch_id = NULL WHERE id = ?1",
                    [&prov.worktree_id],
                )
                .map_err(|e| store_err("clear pre-provisioned race worktree owner", e))?;
            Ok(())
        });
        contestants.push(RaceContestant {
            task_id,
            provider_instance: resolved.provider_instance.to_string(),
            model_id: actual_model,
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

/// Store-level multi-model race creation invoked directly from `race.create` wire dispatch (R3-01 / CR-20 / R4-10).
/// Pre-validates all contestants via `resolve_provider_model`, creates real claimable tasks (`planOnly: false`)
/// with explicit `providerInstance` + `modelId`, isolated branches/worktrees/budgets, and rolls back ONLY
/// newly created Git objects on any mid-way failure!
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
    create_multi_model_race_in_store_with_hook(
        store,
        worktree_base,
        repo_root,
        run_id,
        base_ref,
        objective,
        models,
        per_model_budget_nano,
        now,
        &|_| Ok(()),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_multi_model_race_in_store_with_hook(
    store: &mut OrchestrationStore,
    worktree_base: &Path,
    repo_root: &Path,
    run_id: &str,
    base_ref: &str,
    objective: &str,
    models: &[String],
    per_model_budget_nano: u128,
    now: i64,
    before_contestant_git: &dyn Fn(usize) -> Result<(), OrchestrationError>,
) -> Result<CreatedRace, OrchestrationError> {
    if models.len() < 2 {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.raceNeedsMultipleModels",
        ));
    }
    if objective.trim().is_empty() {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidRunInput",
        ));
    }
    // R4-10: Pre-validate ALL models BEFORE creating any SQLite or Git state!
    let mut resolved_models = Vec::with_capacity(models.len());
    for model in models {
        resolved_models.push((model.clone(), resolve_provider_model(model, None)?));
    }
    let canon_repo = std::fs::canonicalize(repo_root).map_err(|_| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRepoRoot")
    })?;
    std::fs::create_dir_all(worktree_base).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.worktreeBaseCreate",
        )
    })?;
    let base_commit = WorktreeManager::run_safe_git(
        &canon_repo,
        &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
    )?;
    let race_id = format!("race-{}", uuid::Uuid::new_v4().simple());
    let mut contestants = Vec::new();
    let mut created_git: Vec<(PathBuf, String)> = Vec::new();

    let build_res: Result<(), OrchestrationError> = (|| {
        for (idx, (raw_model, resolved)) in resolved_models.into_iter().enumerate() {
            let actual_model = resolved.model.unwrap_or(raw_model);
            let slug = actual_model
                .to_ascii_lowercase()
                .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
            let branch = format!("race/{}/{}-{}", &race_id[5..11], idx + 1, slug);
            let budget_scope_key = format!("race:{race_id}:{}-{slug}", idx + 1);
            let est_turn_nano = per_model_budget_nano.min(100_000_000).max(1);
            store.set_budget_policy(&budget_scope_key, per_model_budget_nano, None, now)?;
            let (task_id, _, _) = store.create_task(
                &CreateTaskParams {
                    run_id: run_id.to_string(),
                    title: format!("[Race {}] {objective}", actual_model),
                    agent_id: resolved.provider_instance.to_string(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({
                        "raceId": race_id,
                        "providerInstance": resolved.provider_instance,
                        "modelId": actual_model,
                        "objective": objective,
                        "budgetScopeKey": budget_scope_key,
                        "budgetLimitNano": per_model_budget_nano.to_string(),
                        "estimatedTurnNano": est_turn_nano.to_string(),
                        "planOnly": false
                    }),
                    requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                    branch: Some(branch.clone()),
                },
                now,
            )?;
            before_contestant_git(idx)?;
            let wt_id = format!("wt-race-{}-{}", &race_id[5..11], idx + 1);
            let wt_path = worktree_base.join(&wt_id);
            let wt_str = wt_path.to_string_lossy().into_owned();
            WorktreeManager::run_safe_git(
                &canon_repo,
                &["worktree", "add", "-b", &branch, &wt_str, &base_commit],
            )?;
            created_git.push((wt_path.clone(), branch.clone()));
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
                        canon_repo.to_string_lossy().as_ref(),
                        wt_str,
                        branch,
                        base_commit,
                        now
                    ],
                )
                .map_err(|e| store_err("insert race worktree", e))?;
            contestants.push(RaceContestant {
                task_id,
                provider_instance: resolved.provider_instance.to_string(),
                model_id: actual_model,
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
        Ok(())
    })();

    if let Err(err) = build_res {
        rollback_created_race_git(&canon_repo, &created_git);
        return Err(err);
    }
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

/// Human selects one race winner ONLY from contestants that actually ran, settled with `succeeded`,
/// and have no unverified effects — while preserving every losing dirty worktree (R3-01 / T5).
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
    let race_row: Option<(String, Option<String>)> = store
        .conn
        .query_row(
            "SELECT run_id, winner_task_id FROM races WHERE race_id = ?1",
            [race_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup race state", e))?;
    let Some((run_id, existing_winner)) = race_row else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.raceNotFound",
        ));
    };
    if existing_winner.is_some() {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.raceAlreadySettled",
        ));
    }

    // R3-01: Verify the selected winner actually executed and settled cleanly with a succeeded dispatch!
    let task_row: Option<(String, i64)> = store
        .conn
        .query_row(
            "SELECT state, attempt_count FROM tasks WHERE id = ?1",
            [winner_task_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup race winner task", e))?;
    let Some((task_state, attempt_count)) = task_row else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.taskNotFound",
        ));
    };
    if task_state != "completed" || attempt_count < 1 {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.raceWinnerNotCompleted",
        ));
    }
    let winner_dispatch_id: Option<String> = store
        .conn
        .query_row(
            "SELECT id FROM dispatches
             WHERE task_id = ?1 AND state = 'settled' AND outcome = 'succeeded'
             ORDER BY attempt_seq DESC LIMIT 1",
            [winner_task_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| store_err("lookup race winner dispatch", e))?;
    let Some(winner_dispatch_id) = winner_dispatch_id else {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.raceWinnerNotCompleted",
        ));
    };
    let has_unknown_effect: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM effects WHERE task_id = ?1 AND state = 'unknown')",
            [winner_task_id],
            |r| r.get(0),
        )
        .unwrap_or(true);
    if has_unknown_effect {
        return Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.effectUnknown",
        ));
    }

    let mut preserved = Vec::new();
    for c in contestants {
        if c.task_id != winner_task_id && c.worktree_path.exists() {
            preserved.push(c.worktree_path.to_string_lossy().into_owned());
        }
    }
    let updated = store
        .conn
        .execute(
            "UPDATE races SET winner_task_id = ?2, settled_at = ?3
             WHERE race_id = ?1 AND winner_task_id IS NULL",
            params![race_id, winner_task_id, now],
        )
        .map_err(|e| store_err("settle race winner", e))?;
    if updated != 1 {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.raceAlreadySettled",
        ));
    }
    let _ = store.append_event(
        Some(&run_id),
        race_id,
        2,
        "race.winner_selected",
        &json!({
            "raceId": race_id,
            "winnerTaskId": winner_task_id,
            "winnerDispatchId": winner_dispatch_id,
            "preservedLosingWorktrees": preserved
        }),
        now,
    );
    Ok(RaceSelectionReceipt {
        race_id: race_id.to_string(),
        winner_task_id: winner_task_id.to_string(),
        winner_dispatch_id,
        preserved_losing_worktrees: preserved,
    })
}
