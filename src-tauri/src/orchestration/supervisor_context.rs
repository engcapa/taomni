//! Repo/OID pinning resolution, upstream DAG artifact checkout, and structured launch brief
//! builder extracted from `supervisor_launch.rs` (R4-07).

use super::contract::{ErrorCode, OrchestrationError};
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use super::supervisor::SupervisorConfig;
use super::worktree_mgr::WorktreeManager;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Return true if a task requires an authorized Git repository (code phases, revision tasks, or worktree scopes).
pub(crate) fn task_requires_git_repo(spec: &Value, requested_scope_raw: &str) -> bool {
    if spec
        .get("phase")
        .and_then(Value::as_str)
        .is_some_and(|p| matches!(p, "analyze" | "implement" | "verify"))
    {
        return true;
    }
    if spec
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|k| k == "review_revision")
    {
        return true;
    }
    let scopes: Vec<String> = serde_json::from_str(requested_scope_raw).unwrap_or_default();
    scopes
        .iter()
        .any(|s| s == "worktree:read" || s == "worktree:write" || s == "worktree:exec")
}

/// Resolve the authoritative `(repo_root, base_commit_or_ref)` for a dispatch launch (R4-07).
/// - If `runs.pinned_repo_root` / `runs.pinned_base_commit` are set, strictly verifies BOTH still exist.
/// - Otherwise resolves `project_id` or `config.default_repo_root` if it is a valid Git repository.
/// - NEVER silently falls back to an empty non-Git directory when `is_code_task == true`!
pub(crate) fn resolve_launch_repo_and_base(
    service: &OrchestrationService,
    config: &SupervisorConfig,
    run_id: &str,
    project_id: &str,
    base_ref: &str,
    is_code_task: bool,
) -> Result<Option<(PathBuf, String)>, OrchestrationError> {
    let pinned: Option<(Option<String>, Option<String>)> = service
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT pinned_repo_root, pinned_base_commit FROM runs WHERE id = ?1",
                    [run_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())
        })
        .ok()
        .flatten();

    if let Some((Some(pinned_root), pinned_commit)) = pinned {
        let root_path = PathBuf::from(&pinned_root);
        if !root_path.join(".git").exists() {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.pinnedRepoUnavailable",
            ));
        }
        let target_ref = pinned_commit.unwrap_or_else(|| base_ref.to_string());
        let verified_oid = WorktreeManager::run_safe_git(
            &root_path,
            &["rev-parse", "--verify", &format!("{target_ref}^{{commit}}")],
        )
        .map_err(|_| {
            OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.pinnedCommitMissing")
        })?;
        return Ok(Some((root_path, verified_oid)));
    }

    let project_path = PathBuf::from(project_id.trim());
    if project_path.join(".git").exists() {
        let canon = std::fs::canonicalize(&project_path).unwrap_or(project_path);
        let oid = WorktreeManager::run_safe_git(
            &canon,
            &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
        )?;
        return Ok(Some((canon, oid)));
    }

    if let Some(ref fallback) = config.default_repo_root {
        if fallback.join(".git").exists() {
            let canon = std::fs::canonicalize(fallback).unwrap_or_else(|_| fallback.clone());
            let oid = WorktreeManager::run_safe_git(
                &canon,
                &["rev-parse", "--verify", &format!("{base_ref}^{{commit}}")],
            )?;
            return Ok(Some((canon, oid)));
        }
    }

    if is_code_task {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidRepoRoot",
        ));
    }
    Ok(None)
}

#[derive(Debug, Clone)]
pub(crate) struct UpstreamArtifactSummary {
    pub(crate) task_id: String,
    pub(crate) title: String,
    pub(crate) state: String,
    pub(crate) artifact_ref: Option<String>,
    pub(crate) tree_oid: Option<String>,
    pub(crate) diff_summary: Option<String>,
}

/// Collect upstream tasks (explicit DAG `task_dependencies`, `spec.originTaskId`, `parent_task_id`)
/// along with their latest preserved `worktree_artifacts` entries (R4-07).
pub(crate) fn load_upstream_artifacts(
    store: &OrchestrationStore,
    task_id: &str,
    parent_task_id: Option<&str>,
    spec: &Value,
) -> Vec<UpstreamArtifactSummary> {
    let mut upstream_ids: Vec<String> = Vec::new();
    if let Ok(mut stmt) = store
        .conn
        .prepare("SELECT depends_on_task_id FROM task_deps WHERE task_id = ?1")
    {
        if let Ok(iter) = stmt.query_map([task_id], |r| r.get::<_, String>(0)) {
            for dep in iter.flatten() {
                if !upstream_ids.contains(&dep) {
                    upstream_ids.push(dep);
                }
            }
        }
    }
    if let Some(origin) = spec
        .get("originTaskId")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        let s = origin.to_string();
        if !upstream_ids.contains(&s) {
            upstream_ids.push(s);
        }
    }
    if let Some(parent) = parent_task_id.filter(|s| !s.trim().is_empty()) {
        let s = parent.to_string();
        if !upstream_ids.contains(&s) {
            upstream_ids.push(s);
        }
    }

    let mut out = Vec::new();
    for uid in upstream_ids {
        let row: Option<(String, String)> = store
            .conn
            .query_row(
                "SELECT title, state FROM tasks WHERE id = ?1",
                [&uid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let Some((title, state)) = row else {
            continue;
        };
        let art: Option<(String, String, String)> = store
            .conn
            .query_row(
                "SELECT artifact_ref, tree_oid, COALESCE(snapshot_id, '')
                 FROM worktree_artifacts
                 WHERE task_id = ?1 AND tree_oid != ''
                 ORDER BY preserved_at_ms DESC LIMIT 1",
                [&uid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (artifact_ref, tree_oid, diff_summary) = match art {
            Some((r, t, d)) => (Some(r), Some(t), Some(d)),
            None => (None, None, None),
        };
        out.push(UpstreamArtifactSummary {
            task_id: uid,
            title,
            state,
            artifact_ref,
            tree_oid,
            diff_summary,
        });
    }
    out
}

/// Materialize the most recent upstream preserved Git tree into `worktree_path` so downstream
/// `implement` / `verify` / `review_revision` stages actually read & test upstream changes (R4-07)!
pub(crate) fn materialize_upstream_artifact_tree(
    worktree_path: &Path,
    upstreams: &[UpstreamArtifactSummary],
) -> Result<Option<String>, OrchestrationError> {
    let candidate = upstreams
        .iter()
        .rev()
        .find_map(|u| u.tree_oid.as_deref().filter(|t| !t.trim().is_empty()));
    let Some(tree_oid) = candidate else {
        return Ok(None);
    };
    // Verify tree object exists in the repository before resetting the worktree index & files.
    WorktreeManager::run_safe_git(
        worktree_path,
        &["rev-parse", "--verify", &format!("{tree_oid}^{{tree}}")],
    )?;
    WorktreeManager::run_safe_git(worktree_path, &["read-tree", "--reset", "-u", tree_oid])?;
    Ok(Some(tree_oid.to_string()))
}

/// Build the full structured launch brief containing full Run objective (never truncated to 48 chars),
/// phase, task spec, upstream artifact references, and review annotations for revision tasks (R4-07).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_structured_launch_brief(
    store: &OrchestrationStore,
    task_id: &str,
    dispatch_id: &str,
    title: &str,
    objective: &str,
    spec_raw: &str,
    spec: &Value,
    upstreams: &[UpstreamArtifactSummary],
    materialized_tree: Option<&str>,
) -> String {
    let mut lines = vec![
        format!("TASK:{task_id}:{dispatch_id}:{title}"),
        format!("RUN_OBJECTIVE: {objective}"),
    ];
    if let Some(phase) = spec.get("phase").and_then(Value::as_str) {
        lines.push(format!("PHASE: {phase}"));
    }
    if let Some(kind) = spec.get("kind").and_then(Value::as_str) {
        lines.push(format!("KIND: {kind}"));
    }
    if let Some(tree) = materialized_tree {
        lines.push(format!("MATERIALIZED_ARTIFACT_TREE: {tree}"));
    }
    if !upstreams.is_empty() {
        lines.push("UPSTREAM_RESULTS:".into());
        for u in upstreams {
            lines.push(format!(
                "- task={} state={} title={} artifactRef={} treeOid={} diff={}",
                u.task_id,
                u.state,
                u.title,
                u.artifact_ref.as_deref().unwrap_or("none"),
                u.tree_oid.as_deref().unwrap_or("none"),
                u.diff_summary.as_deref().unwrap_or("{}")
            ));
        }
    }
    if let Some(origin_tid) = spec.get("originTaskId").and_then(Value::as_str) {
        if let Ok(mut stmt) = store.conn.prepare(
            "SELECT file_path, start_line, end_line, body, state
             FROM reviews WHERE task_id = ?1 ORDER BY created_at ASC",
        ) {
            if let Ok(rows) = stmt.query_map(params![origin_tid], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            }) {
                let notes: Vec<String> = rows
                    .flatten()
                    .map(|(fp, sl, el, body, st)| format!("- [{st}] {fp}:L{sl}-L{el} {body}"))
                    .collect();
                if !notes.is_empty() {
                    lines.push("REVIEW_ANNOTATIONS:".into());
                    lines.extend(notes);
                }
            }
        }
    }
    if !spec_raw.trim().is_empty() && spec_raw.trim() != "{}" {
        lines.push(format!("TASK_SPEC: {spec_raw}"));
    }
    lines.join("\n")
}
