//! Atomic plan creation and the durable review mailbox for saved plans.
use super::contract::{
    CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError, SendMailParams,
};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use super::worktree_mgr::WorktreeManager;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[path = "plan_permissions.rs"]
mod permissions;
pub(super) use permissions::is_optional_plan_scope;

fn looks_like_filesystem_path(raw: &str) -> bool {
    let t = raw.trim();
    t.starts_with('/')
        || t.starts_with("./")
        || t.starts_with("../")
        || (t.len() >= 3 && t.as_bytes()[1] == b':' && matches!(t.as_bytes()[2], b'\\' | b'/'))
}

fn resolve_git_repo_and_commit(
    project_id: &str,
    base_ref: &str,
) -> Result<Option<(PathBuf, String)>> {
    let trimmed = project_id.trim();
    let path = Path::new(trimmed);
    if path.join(".git").exists() {
        let canon = std::fs::canonicalize(path).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRepoRoot")
        })?;
        let oid = WorktreeManager::run_safe_git(
            &canon,
            &[
                "rev-parse",
                "--verify",
                &format!("{}^{{commit}}", base_ref.trim()),
            ],
        )
        .map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidCommit")
        })?;
        return Ok(Some((canon, oid)));
    }
    if looks_like_filesystem_path(trimmed) || path.exists() {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidRepoRoot",
        ));
    }
    Ok(None)
}

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Note {
    id: String,
    task_id: String,
    snapshot_id: String,
    start_line: i64,
    end_line: i64,
    body: String,
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

fn review(task: &Value) -> Value {
    let document = json!({
        "task": task["id"],"title":task["title"],"agent":task["agentId"],
        "branch":task["branch"], "run":task["runId"]
    });
    let text = serde_json::to_string_pretty(&document).expect("JSON value");
    let lines: Vec<_> = text
        .lines()
        .enumerate()
        .map(|(idx, line)| json!({"line":idx+1,"text":line,"kind":"ctx"}))
        .collect();
    json!({"path":"plan.json","id":hex::encode(Sha256::digest(text.as_bytes())),"lines":lines})
}

impl OrchestrationStore {
    pub(crate) fn create_plan(
        &mut self,
        subject: &str,
        input: &CreateRunParams,
        now: i64,
    ) -> Result<(String, String, u64)> {
        self.create_scoped_plan(subject, input, &[], now)
    }

    pub(super) fn create_scoped_plan(
        &mut self,
        subject: &str,
        input: &CreateRunParams,
        optional_scope: &[String],
        now: i64,
    ) -> Result<(String, String, u64)> {
        if input.lead_agent.trim().is_empty()
            || input.policy_ref.is_some()
            || input.objective.len() > 16384
        {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidRunInput",
            ));
        }
        let peer = super::acp_peer::requested(&input.lead_agent)
            .then(super::acp_peer::Pin::configured)
            .transpose()?;
        let model_review = optional_scope.iter().any(|s| s == "model.request");
        if model_review
            && (!cfg!(target_os = "linux")
                || optional_scope.len() != 1
                || !matches!(input.lead_agent.as_str(), "Claude Code" | "Codex"))
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.invalidApprovedScope",
            ));
        }
        let pty = super::pty_catalog::plan(&input.lead_agent, &input.objective, optional_scope)?;
        let single = model_review || pty.is_some();
        let resolved_repo = resolve_git_repo_and_commit(&input.project_id, &input.base_ref)?;
        let (run_id, mut seq) = self.create_run(subject, input, now)?;
        if let Some((ref repo_root, ref base_commit)) = resolved_repo {
            self.conn
                .execute(
                    "UPDATE runs SET pinned_repo_root = ?2, pinned_base_commit = ?3 WHERE id = ?1",
                    params![
                        run_id,
                        super::checkpoint_git::checked_path(&repo_root)?,
                        base_commit
                    ],
                )
                .map_err(|e| store_err("pin run repo commit", e))?;
        }
        let mut ids = Vec::<String>::new();
        let full_objective = input.objective.trim().to_string();
        let objective: String = full_objective.chars().take(48).collect();
        let steps = if input.lead_agent == "Taomni Built-in" {
            [
                ("analyze", format!("Inspect tree: {objective}")),
                ("implement", "Compare index with pinned commit".into()),
                ("verify", "Verify checkout integrity".into()),
            ]
        } else {
            [
                ("analyze", format!("Analyze & scope: {objective}")),
                (
                    "implement",
                    format!("Implement changes for {}", input.project_id.trim()),
                ),
                ("verify", "Verify tests & diff review".to_owned()),
            ]
        };
        let mut base_scope = if single || input.lead_agent == "Taomni Built-in" {
            vec!["worktree:read".into()]
        } else {
            vec!["worktree:read".into(), "worktree:write".into()]
        };
        if input.lead_agent != "Taomni Built-in" {
            base_scope.extend(
                optional_scope
                    .iter()
                    .filter(|scope| is_optional_plan_scope(scope))
                    .cloned(),
            );
        }
        // A personally reviewed model request is an isolated read-only
        // analysis. Do not mint implementation or alternate-provider tasks.
        for (phase, title) in steps.into_iter().take(if single { 1 } else { 3 }) {
            let mut params = CreateTaskParams {
                run_id: run_id.clone(),
                title,
                agent_id: if phase == "verify" && input.lead_agent != "Taomni Built-in" {
                    "Codex".into()
                } else {
                    input.lead_agent.clone()
                },
                parent_task_id: None,
                depends_on: ids.last().cloned().into_iter().collect(),
                branch: Some(format!("task/{run_id}/{phase}")),
                spec: json!({
                    "phase": phase,
                    "planOnly": true,
                    "objective": full_objective,
                    "projectId": input.project_id.trim(),
                    "baseRef": input.base_ref.trim(),
                    "pinnedBaseCommit": resolved_repo.as_ref().map(|(_, oid)| oid.clone()),
                }),
                requested_scope: base_scope.clone(),
            };
            if let Some(peer) = peer
                .as_ref()
                .filter(|_| super::acp_peer::requested(&params.agent_id))
            {
                params.spec["acpPeerRef"] = json!(peer.binding());
            }
            if let Some(binding) = &pty {
                params.spec["ptyPeerRef"] = json!(binding);
            }
            let (id, _, watermark) = self.create_task(&params, now)?;
            ids.push(id);
            seq = watermark;
        }
        Ok((run_id, ids.remove(0), seq))
    }

    /// The stored plan decision, not the terminal task status, is authoritative.
    /// Built-in inspection is explicitly started locally and can retain planOnly
    /// after a genuine attempt; an untouched preview never confers authority.
    pub(super) fn verify_task_execution_approval(&self, task: &str) -> Result<()> {
        let denied: bool = self
            .conn
            .query_row(
                "SELECT json_type(spec_json,'$.cancelledBy') IS NOT NULL OR
                 (COALESCE(json_extract(spec_json,'$.planOnly'),0)=1
                  AND (agent_id!='Taomni Built-in' OR attempt_count=0))
             FROM tasks WHERE id=?1",
                [task],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check execution approval", e))?;
        if denied {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.planAlreadyDecided",
            ));
        }
        Ok(())
    }

    fn planned_tasks(&self, run_id: &str, include_running: bool) -> Result<Vec<String>> {
        self.conn
            .prepare(
                "SELECT id FROM tasks
                 WHERE run_id = ?1
                   AND COALESCE(json_extract(spec_json, '$.planOnly'), 0) = 1
                   AND (state IN ('pending', 'ready') OR (?2 AND state='running'))
                 ORDER BY created_at ASC, rowid ASC",
            )
            .and_then(|mut s| {
                s.query_map(params![run_id, include_running], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("query planned tasks", e))
    }

    // Inspection stages are dependency siblings. Stopping just one would strand the others.
    pub(crate) fn stop_inspection_plan(
        &mut self,
        task: &str,
        subject: &str,
        now: i64,
    ) -> Result<Option<Vec<String>>> {
        use rusqlite::OptionalExtension;
        let run:Option<String>=self.conn.query_row(
            "SELECT t.run_id FROM tasks t JOIN inspection_pins p ON p.run_id=t.run_id
             WHERE t.id=?1 AND t.agent_id='Taomni Built-in' AND t.state IN ('running','pending','ready')
               AND json_extract(t.spec_json,'$.planOnly')=1",
            [task],|r|r.get(0)).optional().map_err(|e|store_err("resolve inspection plan",e))?;
        let Some(run) = run else {
            return Ok(None);
        };
        let ids = self.planned_tasks(&run, true)?;
        self.approve_or_cancel_plan(&run, subject, "cancel", None, None, None, now)?;
        Ok(Some(ids))
    }

    /// Atomically approve (unlocking `planOnly` tasks for production supervisor claiming) OR cancel
    /// a previewed Run created by `run.plan` (R3-01). Verifies bound project/baseRef and prevents double approval.
    pub(crate) fn approve_or_cancel_plan(
        &mut self,
        run_id: &str,
        subject: &str,
        decision: &str,
        expected_project_id: Option<&str>,
        expected_base_ref: Option<&str>,
        approved_scope: Option<&[String]>,
        now: i64,
    ) -> Result<(usize, u64)> {
        if self.conn.is_autocommit() {
            return self.atomic(|store| {
                store.approve_or_cancel_plan(
                    run_id,
                    subject,
                    decision,
                    expected_project_id,
                    expected_base_ref,
                    approved_scope,
                    now,
                )
            });
        }
        use rusqlite::OptionalExtension;
        let run_row: Option<(String, String, String, String, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT state, project_id, base_ref, lead_agent, pinned_repo_root, pinned_base_commit
                 FROM runs WHERE id = ?1",
                [run_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("lookup run for plan approval", e))?;
        let Some((
            run_state,
            project_id,
            base_ref,
            lead_agent,
            pinned_repo_root,
            pinned_base_commit,
        )) = run_row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.runNotFound",
            ));
        };
        if decision == "approve" {
            super::acp_peer::check_approval(self, run_id, &lead_agent)?;
        }
        if lead_agent == "Taomni Built-in" && decision == "approve" {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.builtInRequiresLocalInspect",
            ));
        }
        if run_state != "active" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.runNotActive",
            ));
        }
        if let Some(exp_proj) = expected_project_id {
            if exp_proj.trim() != project_id {
                return Err(OrchestrationError::new(
                    ErrorCode::PreviewStale,
                    false,
                    "orch.error.previewStale",
                ));
            }
        }
        if let Some(exp_base) = expected_base_ref {
            if exp_base.trim() != base_ref {
                return Err(OrchestrationError::new(
                    ErrorCode::PreviewStale,
                    false,
                    "orch.error.previewStale",
                ));
            }
        }

        let planned_ids = self.planned_tasks(
            run_id,
            lead_agent == "Taomni Built-in" && decision == "cancel",
        )?;
        if planned_ids.is_empty() {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.planAlreadyDecided",
            ));
        }

        match decision {
            "approve" => {
                // R4-07: Verify pinned Git repository & commit OID have not drifted since `run.plan`!
                let live_repo = resolve_git_repo_and_commit(&project_id, &base_ref)?;
                let mut approved_oid = pinned_base_commit.clone();
                if let Some(ref pinned_oid) = pinned_base_commit {
                    let Some((ref live_root, ref live_oid)) = live_repo else {
                        return Err(OrchestrationError::new(
                            ErrorCode::PreviewStale,
                            false,
                            "orch.error.pinnedRepoUnavailable",
                        ));
                    };
                    if pinned_repo_root
                        .as_deref()
                        .is_some_and(|p| Path::new(p) != live_root.as_path())
                        || live_oid != pinned_oid
                    {
                        return Err(OrchestrationError::new(
                            ErrorCode::PreviewStale,
                            false,
                            "orch.error.baseCommitDrifted",
                        ));
                    }
                    approved_oid = Some(live_oid.clone());
                } else if let Some((ref live_root, ref live_oid)) = live_repo {
                    self.conn
                        .execute(
                            "UPDATE runs SET pinned_repo_root = ?2, pinned_base_commit = ?3 WHERE id = ?1",
                            params![run_id, super::checkpoint_git::checked_path(&live_root)?, live_oid],
                        )
                        .map_err(|e| store_err("pin run repo on approve", e))?;
                    approved_oid = Some(live_oid.clone());
                }
                if let Some(scope) = approved_scope {
                    self.narrow_plan_scope(run_id, scope)?;
                    self.remember_model_plan(run_id,&planned_ids,scope,now)?;
                } else if self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tasks t, json_each(t.requested_scope_json) a
                     WHERE t.run_id=?1 AND json_extract(t.spec_json,'$.planOnly')=1 AND a.value IN ('redis.info_readonly','db.describe_table','viewer.read_docx','fs.stat','document.edit','model.request','pty.review'))",
                    [run_id],|r|r.get::<_,bool>(0)
                ).map_err(|e|store_err("check explicit domain approval",e))? {
                    return Err(OrchestrationError::new(ErrorCode::ScopeDenied,false,"orch.error.invalidApprovedScope"));
                }
                super::pty_catalog::remember(
                    self,
                    &lead_agent,
                    run_id,
                    &planned_ids,
                    approved_scope,
                    now,
                )?;
                for tid in &planned_ids {
                    self.conn
                        .execute(
                            "UPDATE tasks
                             SET spec_json = json_set(spec_json, '$.planOnly', json('false'), '$.approvedBy', ?2, '$.approvedAtMs', ?3),
                                 revision = revision + 1,
                                 updated_at = ?3
                             WHERE id = ?1 AND COALESCE(json_extract(spec_json, '$.planOnly'), 0) = 1",
                            params![tid, subject, now],
                        )
                        .map_err(|e| store_err("unlock planned task", e))?;
                }
                let seq = self
                    .append_event(
                        Some(run_id),
                        run_id,
                        2,
                        "run.approved",
                        &json!({
                            "runId": run_id,
                            "approvedBy": subject,
                            "projectId": project_id,
                            "baseRef": base_ref,
                            "pinnedBaseCommit": approved_oid,
                            "unlockedTaskCount": planned_ids.len()
                        }),
                        now,
                    )
                    .map_err(|e| store_msg_err(&e))?;
                Ok((planned_ids.len(), seq))
            }
            "cancel" => {
                for tid in &planned_ids {
                    self.cancel_task(tid, now)?;
                    self.conn
                        .execute(
                            "UPDATE tasks
                             SET spec_json = json_set(spec_json, '$.planOnly', json('false'), '$.cancelledBy', ?2),
                                 failure_reason = 'PLAN_CANCELLED_UNAPPROVED', updated_at = ?3
                             WHERE id = ?1",
                            params![tid, subject, now],
                        )
                        .map_err(|e| store_err("cancel planned task", e))?;
                }
                self.settle_terminal_run(run_id, now)?;
                let seq = self
                    .append_event(
                        Some(run_id),
                        run_id,
                        2,
                        "run.plan_cancelled",
                        &json!({
                            "runId": run_id,
                            "cancelledBy": subject,
                            "cancelledTaskCount": planned_ids.len()
                        }),
                        now,
                    )
                    .map_err(|e| store_msg_err(&e))?;
                Ok((planned_ids.len(), seq))
            }
            _ => Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidPlanDecision",
            )),
        }
    }

    pub(crate) fn project_reviews(&self, tasks: &mut Value) -> Result<Value> {
        if let Some(rows) = tasks.as_array_mut() {
            for row in rows {
                let task_id = row["id"].as_str().unwrap_or_default();
                let real_snap: Option<(
                    String,
                    String,
                    Option<String>,
                    String,
                    String,
                    String,
                    String,
                    Option<String>,
                )> = self
                    .conn
                    .query_row(
                        "SELECT snapshot_id, file_path, old_path, base_commit, base_blob, reviewed_blob, diff_lines_json, viewed_blob
                         FROM review_snapshots WHERE task_id = ?1 ORDER BY revision DESC, created_at DESC LIMIT 1",
                        [task_id],
                        |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                                r.get(5)?,
                                r.get(6)?,
                                r.get(7)?,
                            ))
                        },
                    )
                    .ok();
                row["review"] = if let Some((
                    snapshot_id,
                    file_path,
                    old_path,
                    base_commit,
                    base_blob,
                    reviewed_blob,
                    lines_json,
                    viewed_blob,
                )) = real_snap
                {
                    let lines: Value =
                        serde_json::from_str(&lines_json).unwrap_or_else(|_| json!([]));
                    let viewed = viewed_blob.as_deref() == Some(reviewed_blob.as_str());
                    json!({
                        "id": snapshot_id,
                        "path": file_path,
                        "oldPath": old_path,
                        "baseCommit": base_commit,
                        "baseBlob": base_blob,
                        "reviewedBlob": reviewed_blob,
                        "viewed": viewed,
                        "lines": lines
                    })
                } else {
                    review(row)
                };
            }
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT r.id, r.task_id, r.snapshot_id, r.file_path, r.start_line, r.end_line,
                        r.body, r.state, r.base_blob, r.reviewed_blob,
                        (SELECT s.diff_lines_json FROM review_snapshots s WHERE s.snapshot_id = r.snapshot_id)
                 FROM reviews r ORDER BY r.created_at, r.rowid",
            )
            .map_err(|e| store_err("read annotations", e))?;
        let rows = stmt
            .query_map([], |r| {
                let start_line: i64 = r.get(4)?;
                let end_line: i64 = r.get(5)?;
                let state: String = r.get(7)?;
                let snap_lines_raw: Option<String> = r.get(10)?;
                let original_snippet = if state == "outdated" {
                    snap_lines_raw
                        .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
                        .map(|entries| {
                            entries
                                .into_iter()
                                .filter(|e| e["kind"] != "del")
                                .filter(|e| {
                                    let ln = e["line"].as_i64().unwrap_or(0);
                                    ln >= start_line && ln <= end_line
                                })
                                .filter_map(|e| e["text"].as_str().map(ToOwned::to_owned))
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                } else {
                    None
                };
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "taskId": r.get::<_, String>(1)?,
                    "snapshotId": r.get::<_, String>(2)?,
                    "filePath": r.get::<_, String>(3)?,
                    "startLine": start_line,
                    "endLine": end_line,
                    "body": r.get::<_, String>(6)?,
                    "status": state,
                    "baseBlob": r.get::<_, String>(8)?,
                    "reviewedBlob": r.get::<_, String>(9)?,
                    "originalSnippet": original_snippet
                }))
            })
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|e| store_err("annotation rows", e))?;
        Ok(Value::Array(rows))
    }

    pub(crate) fn review_command(
        &mut self,
        cmd: &str,
        p: &Value,
        subject: &str,
        now: i64,
    ) -> Result<(String, u64)> {
        let task_id = p["taskId"].as_str().ok_or_else(stale)?;
        let tasks = self.list_tasks_json(None)?;
        let task = tasks
            .as_array()
            .and_then(|tasks| tasks.iter().find(|t| t["id"] == task_id))
            .ok_or_else(stale)?;
        let run = task["runId"].as_str().ok_or_else(stale)?;
        let task_state = task["state"].as_str().unwrap_or("");
        let real_snap: Option<(String, String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT snapshot_id, file_path, base_blob, reviewed_blob, diff_lines_json
                 FROM review_snapshots WHERE task_id = ?1 ORDER BY revision DESC, created_at DESC LIMIT 1",
                [task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .ok();
        let (snapshot, file_path, base_blob, reviewed_blob, max_lines) =
            if let Some((sid, path, b_blob, r_blob, lines_raw)) = real_snap {
                let entries: Vec<Value> = serde_json::from_str(&lines_raw).unwrap_or_default();
                let max = entries
                    .iter()
                    .filter_map(|e| e["line"].as_i64())
                    .max()
                    .unwrap_or(entries.len() as i64);
                (sid, path, b_blob, r_blob, max)
            } else {
                let doc = review(task);
                let sid = doc["id"].as_str().ok_or_else(stale)?.to_string();
                let max = doc["lines"].as_array().ok_or_else(stale)?.len() as i64;
                (sid.clone(), "plan.json".to_string(), sid.clone(), sid, max)
            };
        if p["snapshotId"] != snapshot.as_str() {
            return Err(stale());
        }
        match cmd {
            "review.annotate" => {
                let note: Note = serde_json::from_value(p.clone()).map_err(|_| stale())?;
                if note.task_id != task_id
                    || note.snapshot_id != snapshot
                    || note.start_line < 1
                    || note.end_line < note.start_line
                    || note.end_line > max_lines
                    || note.body.trim().is_empty()
                    || note.body.len() > 8192
                {
                    return Err(stale());
                }
                self.conn
                    .execute(
                        "INSERT INTO reviews(id,task_id,snapshot_id,revision,base_blob,reviewed_blob,file_path,side,start_line,end_line,hunk_hash,body,state,created_at)
                         VALUES(?1,?2,?3,1,?4,?5,?6,'modified',?7,?8,?5,?9,'draft',?10)",
                        params![
                            note.id,
                            task_id,
                            snapshot,
                            base_blob,
                            reviewed_blob,
                            file_path,
                            note.start_line,
                            note.end_line,
                            note.body,
                            now
                        ],
                    )
                    .map_err(|e| store_err("insert review", e))?;
            }
            "review.send" => {
                let batch = Uuid::new_v4().to_string();
                let ids = p["ids"]
                    .as_array()
                    .filter(|v| !v.is_empty() && v.len() <= 256)
                    .ok_or_else(stale)?;
                for id in ids {
                    let count = self
                        .conn
                        .execute(
                            "UPDATE reviews SET batch_id=?1,state='sent' WHERE id=?2 AND task_id=?3 AND snapshot_id=?4 AND state='draft'",
                            params![batch, id.as_str().ok_or_else(stale)?, task_id, snapshot],
                        )
                        .map_err(|e| store_err("send review", e))?;
                    if count != 1 {
                        return Err(stale());
                    }
                }
                if task_state == "completed" {
                    let (followup_id, _) =
                        self.create_followup_revision_task(task_id, &snapshot, &batch, now)?;
                    let followup_run: String = self
                        .conn
                        .query_row(
                            "SELECT run_id FROM tasks WHERE id = ?1",
                            [&followup_id],
                            |r| r.get(0),
                        )
                        .map_err(|e| store_err("lookup followup run", e))?;
                    self.send_mail(
                        subject,
                        &SendMailParams {
                            run_id: followup_run,
                            mailbox_id: followup_id.clone(),
                            recipients: vec![followup_id],
                            message_type: "plan.review".into(),
                            body: json!({"batchId":batch,"snapshotId":snapshot,"ids":ids})
                                .to_string(),
                            reply_to: None,
                        },
                        now,
                    )?;
                } else {
                    self.send_mail(
                        subject,
                        &SendMailParams {
                            run_id: run.into(),
                            mailbox_id: task_id.into(),
                            recipients: vec![task_id.into()],
                            message_type: "plan.review".into(),
                            body: json!({"batchId":batch,"snapshotId":snapshot,"ids":ids})
                                .to_string(),
                            reply_to: None,
                        },
                        now,
                    )?;
                }
            }
            "review.discard" => {
                let count = self
                    .conn
                    .execute(
                        "DELETE FROM reviews WHERE id=?1 AND task_id=?2 AND snapshot_id=?3 AND state='draft'",
                        params![p["id"].as_str().ok_or_else(stale)?, task_id, snapshot],
                    )
                    .map_err(|e| store_err("discard draft", e))?;
                if count != 1 {
                    return Err(stale());
                }
            }
            "review.resolve" => {
                let count = self
                    .conn
                    .execute(
                        "UPDATE reviews SET state='resolved' WHERE id=?1 AND task_id=?2 AND snapshot_id=?3 AND state IN ('sent','outdated')",
                        params![p["id"].as_str().ok_or_else(stale)?, task_id, snapshot],
                    )
                    .map_err(|e| store_err("resolve review", e))?;
                if count != 1 {
                    return Err(stale());
                }
            }
            _ => return Err(stale()),
        }
        let seq = self
            .append_event(
                Some(run),
                task_id,
                1,
                cmd,
                &json!({"taskId":task_id,"snapshotId":snapshot}),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((task_id.to_owned(), seq))
    }
}
