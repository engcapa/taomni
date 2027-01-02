//! Real Git Diff review snapshots, double-sided blob anchors, rename/duplicate remapping,
//! viewed-blob separation, and settled-target follow-up revision tasks (§7, O7 / TASK-13).

use super::contract::{CreateTaskParams, ErrorCode, OrchestrationError};
use super::reviews::{DiffSide, RemapOutcome, ReviewAnchor, remap_review_anchor};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::worktree_mgr::WorktreeManager;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;
use uuid::Uuid;

#[path = "review_ranges.rs"]
pub(super) mod ranges;
#[cfg(test)]
#[path = "review_side_tests.rs"]
mod side_tests;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiffLineEntry {
    pub line: usize,
    pub base_line: Option<usize>,
    pub kind: String, // "ctx" | "add" | "del"
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturedDiffSnapshot {
    pub snapshot_id: String,
    pub task_id: String,
    pub revision: u32,
    pub base_commit: String,
    pub file_path: String,
    pub old_path: Option<String>,
    pub base_blob: String,
    pub reviewed_blob: String,
    pub lines: Vec<DiffLineEntry>,
    pub viewed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemapBatchReport {
    pub remapped_ids: Vec<String>,
    pub outdated_ids: Vec<String>,
}

fn sha256_str(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Capture an immutable Git Diff snapshot for `file_path` (supporting optional rename from `old_path`)
/// between `base_commit` and the current content inside `worktree_path`, storing double-sided blob OIDs
/// in `review_snapshots` (§7 / O7 / TASK-13).
pub fn capture_git_diff_snapshot(
    store: &mut OrchestrationStore,
    task_id: &str,
    worktree_path: &Path,
    base_commit: &str,
    file_path: &str,
    old_path: Option<&str>,
    now: i64,
) -> Result<CapturedDiffSnapshot, OrchestrationError> {
    let base_lookup = old_path.unwrap_or(file_path);
    let base_blob = WorktreeManager::run_safe_git(
        worktree_path,
        &["rev-parse", &format!("{base_commit}:{base_lookup}")],
    )
    .unwrap_or_else(|_| "0000000000000000000000000000000000000000".into());

    let full_file = worktree_path.join(file_path);
    let reviewed_content = std::fs::read_to_string(&full_file).map_err(|_| {
        OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.diffFileMissing")
    })?;
    let reviewed_blob =
        WorktreeManager::run_safe_git(worktree_path, &["hash-object", "--", file_path])
            .unwrap_or_else(|_| sha256_str(&reviewed_content));

    let base_content = if base_blob.chars().all(|c| c == '0') {
        String::new()
    } else {
        // Git metadata helpers trim the terminal newline, but this output
        // is the actual blob text. Preserve its original line coordinates.
        WorktreeManager::run_safe_git_raw(
            worktree_path,
            &["show", &format!("{base_commit}:{base_lookup}")],
        )
        .unwrap_or_default()
    };

    let lines = compute_structured_diff_lines(&base_content, &reviewed_content);
    let next_rev = ranges::next_revision(store, task_id)?;

    let snapshot_id = format!(
        "snap-{}-r{}-{}",
        &sha256_str(&format!(
            "{task_id}:{file_path}:{base_blob}:{reviewed_blob}"
        ))[..12],
        next_rev,
        &Uuid::new_v4().simple().to_string()[..6]
    );
    let lines_json = serde_json::to_string(&lines).unwrap_or_else(|_| "[]".into());
    store
        .conn
        .execute(
            "INSERT INTO review_snapshots
             (snapshot_id, task_id, revision, repo_root, base_commit, file_path, old_path,
              base_blob, reviewed_blob, diff_lines_json, viewed_blob, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL,?11)",
            params![
                snapshot_id,
                task_id,
                next_rev as i64,
                worktree_path.to_string_lossy(),
                base_commit,
                file_path,
                old_path,
                base_blob,
                reviewed_blob,
                lines_json,
                now
            ],
        )
        .map_err(|e| store_err("insert review snapshot", e))?;

    Ok(CapturedDiffSnapshot {
        snapshot_id,
        task_id: task_id.to_string(),
        revision: next_rev,
        base_commit: base_commit.to_string(),
        file_path: file_path.to_string(),
        old_path: old_path.map(ToOwned::to_owned),
        base_blob,
        reviewed_blob,
        lines,
        viewed: false,
    })
}

fn compute_structured_diff_lines(base: &str, modified: &str) -> Vec<DiffLineEntry> {
    let b_lines: Vec<&str> = base.lines().collect();
    let m_lines: Vec<&str> = modified.lines().collect();
    let mut out = Vec::new();
    let max_len = b_lines.len().max(m_lines.len());
    for i in 0..max_len {
        match (b_lines.get(i), m_lines.get(i)) {
            (Some(b), Some(m)) if b == m => out.push(DiffLineEntry {
                line: i + 1,
                base_line: Some(i + 1),
                kind: "ctx".into(),
                text: (*m).to_string(),
            }),
            (Some(b), Some(m)) => {
                out.push(DiffLineEntry {
                    line: i + 1,
                    base_line: Some(i + 1),
                    kind: "del".into(),
                    text: (*b).to_string(),
                });
                out.push(DiffLineEntry {
                    line: i + 1,
                    base_line: None,
                    kind: "add".into(),
                    text: (*m).to_string(),
                });
            }
            (Some(b), None) => out.push(DiffLineEntry {
                line: i + 1,
                base_line: Some(i + 1),
                kind: "del".into(),
                text: (*b).to_string(),
            }),
            (None, Some(m)) => out.push(DiffLineEntry {
                line: i + 1,
                base_line: None,
                kind: "add".into(),
                text: (*m).to_string(),
            }),
            (None, None) => {}
        }
    }
    out
}

impl OrchestrationStore {
    /// Mark a snapshot's specific `reviewed_blob` as viewed (independent of delivery state; §7 / TASK-13).
    pub fn mark_snapshot_viewed(
        &mut self,
        snapshot_id: &str,
        expected_blob: &str,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let updated = self
            .conn
            .execute(
                "UPDATE review_snapshots SET viewed_blob = ?2 WHERE snapshot_id = ?1 AND reviewed_blob = ?2",
                params![snapshot_id, expected_blob],
            )
            .map_err(|e| store_err("mark snapshot viewed", e))?;
        if updated == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::PreviewStale,
                false,
                "orch.error.blobChanged",
            ));
        }
        let _ = self.append_event(
            None,
            snapshot_id,
            1,
            "review.viewed",
            &json!({ "snapshotId": snapshot_id, "viewedBlob": expected_blob }),
            now,
        );
        Ok(true)
    }

    /// Remap existing draft/sent review annotations from a previous snapshot to `new_snapshot_id`,
    /// handling renames (`old_path`), unique moved blocks, modified blocks -> `outdated`, and
    /// duplicate ambiguous blocks -> `outdated` (O7 / TASK-13).
    pub fn remap_reviews_to_snapshot(
        &mut self,
        task_id: &str,
        old_snapshot_id: &str,
        new_snapshot_id: &str,
        now: i64,
    ) -> Result<RemapBatchReport, OrchestrationError> {
        let load_lines = |conn: &rusqlite::Connection,
                          sid: &str|
         -> Result<
            (String, Option<String>, String, String, String),
            OrchestrationError,
        > {
            let row: (String, Option<String>, String, String, String) = conn
                .query_row(
                    "SELECT file_path, old_path, base_blob, reviewed_blob, diff_lines_json
                     FROM review_snapshots WHERE snapshot_id = ?1 AND task_id=?2",
                    [sid, task_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .map_err(|e| store_err("load review snapshot", e))?;
            Ok(row)
        };

        let (old_path_str, _, old_base, old_blob, old_raw) =
            load_lines(&self.conn, old_snapshot_id)?;
        let (new_path_str, _, new_base_blob, new_rev_blob, new_raw) =
            load_lines(&self.conn, new_snapshot_id)?;

        let path_matches = ranges::same_file(self, task_id, old_snapshot_id, new_snapshot_id)?;
        let old_modified = ranges::modified(&old_raw).unwrap_or_default();
        let new_modified = ranges::modified(&new_raw).unwrap_or_default();
        let old_base_lines = ranges::Side::Base.lines(&old_raw);
        let new_base_lines = ranges::Side::Base.lines(&new_raw);
        // A base annotation is comparable only when both snapshots carry
        // the complete same base-side coordinates and original blob.
        let base_lines = old_base_lines
            .as_ref()
            .filter(|lines| old_base == new_base_blob && Some(*lines) == new_base_lines.as_ref());

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, side, start_line, end_line,
                        file_path=?3 AND base_blob=?4 AND reviewed_blob=?5 FROM reviews
                 WHERE task_id = ?1 AND snapshot_id = ?2 AND state IN ('draft','sent')",
            )
            .map_err(|e| store_err("query reviews to remap", e))?;
        let items: Vec<(String, String, i64, i64, bool)> = stmt
            .query_map(
                params![task_id, old_snapshot_id, old_path_str, old_base, old_blob],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(|e| store_err("map reviews", e))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        let mut remapped_ids = Vec::new();
        let mut outdated_ids = Vec::new();
        for (id, side_str, start_line, end_line, original) in items {
            let side = match side_str.as_str() {
                "base" => DiffSide::Base,
                "file" => DiffSide::File,
                _ => DiffSide::Modified,
            };
            let lines = match side_str.as_str() {
                "file" | "modified" => Some((&old_modified, &new_modified)),
                "base" => base_lines.map(|lines| (lines, lines)),
                _ => None,
            };
            if !path_matches
                || !original
                || lines.is_none()
                || (side_str != "file"
                    && (start_line < 1
                        || end_line < start_line
                        || end_line > lines.map_or(0, |(old, _)| old.len() as i64)))
            {
                self.conn
                    .execute(
                        "UPDATE reviews SET state='outdated', revision=revision+1 WHERE id=?1",
                        [&id],
                    )
                    .map_err(|e| store_err("mark review outdated", e))?;
                outdated_ids.push(id);
                continue;
            }
            let (old_lines, new_lines) = lines.expect("validated annotation side");
            let s_idx = (start_line as usize).saturating_sub(1);
            let e_idx = (end_line as usize).min(old_lines.len());
            let anchored = if s_idx < e_idx {
                old_lines[s_idx..e_idx].to_vec()
            } else {
                vec![]
            };
            let anchor = ReviewAnchor {
                snapshot_id: old_snapshot_id.into(),
                revision: 1,
                base_blob: new_base_blob.clone(),
                reviewed_blob: new_rev_blob.clone(),
                file_path: old_path_str.clone(),
                side,
                start_line: start_line as usize,
                end_line: end_line as usize,
                anchored_lines: anchored,
            };
            match remap_review_anchor(&anchor, old_lines, new_lines) {
                RemapOutcome::Remapped {
                    start_line: ns,
                    end_line: ne,
                } => {
                    self.conn
                        .execute(
                            "UPDATE reviews SET snapshot_id = ?2, file_path = ?3,
                             base_blob = ?4, reviewed_blob = ?5, start_line = ?6, end_line = ?7,
                             hunk_hash=?5,revision = revision + 1 WHERE id = ?1",
                            params![
                                id,
                                new_snapshot_id,
                                new_path_str,
                                new_base_blob,
                                new_rev_blob,
                                ns as i64,
                                ne as i64
                            ],
                        )
                        .map_err(|e| store_err("remap review", e))?;
                    remapped_ids.push(id);
                }
                RemapOutcome::Outdated { .. } => {
                    // Retain old snapshot_id & line numbers so UI can display side-by-side comparison!
                    self.conn
                        .execute(
                            "UPDATE reviews SET state='outdated', revision=revision+1 WHERE id=?1",
                            [&id],
                        )
                        .map_err(|e| store_err("mark outdated", e))?;
                    outdated_ids.push(id);
                }
            }
        }
        let _ = self.append_event(
            None,
            task_id,
            1,
            "review.remapped",
            &json!({
                "taskId": task_id,
                "newSnapshotId": new_snapshot_id,
                "remapped": remapped_ids,
                "outdated": outdated_ids
            }),
            now,
        );
        Ok(RemapBatchReport {
            remapped_ids,
            outdated_ids,
        })
    }

    /// When sending review feedback for an ALREADY SETTLED task, create a linked follow-up
    /// revision task preserving the original branch and snapshot reference (§7 / TASK-13).
    pub fn create_followup_revision_task(
        &mut self,
        settled_task_id: &str,
        snapshot_id: &str,
        batch_id: &str,
        now: i64,
    ) -> Result<(String, u64), OrchestrationError> {
        let row: Option<(String, String, String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT run_id, title, agent_id, branch, requested_scope_json, state FROM tasks WHERE id = ?1",
                [settled_task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup settled task", e))?;
        let Some((run_id, title, agent_id, branch, scope_json, state)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.taskNotFound",
            ));
        };
        if state != "completed" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.taskNotSettled",
            ));
        }
        let scope: Vec<String> = serde_json::from_str(&scope_json).unwrap_or_default();
        let (run_state, project_id, base_ref, lead_agent, run_objective, pinned_root, pinned_commit): (
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
        ) = self
            .conn
            .query_row(
                "SELECT state, project_id, base_ref, lead_agent, objective, pinned_repo_root, pinned_base_commit
                 FROM runs WHERE id = ?1",
                [&run_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .map_err(|e| store_err("lookup run for followup", e))?;
        let spec = super::revision_budget::bind_new_followup(
            self,
            settled_task_id,
            &json!({
                "kind": "review_revision",
                "originRunId": run_id,
                "originTaskId": settled_task_id,
                "objective": run_objective,
                "snapshotId": snapshot_id,
                "batchId": batch_id,
                "planOnly": false
            }),
            run_state != "active",
        )?;
        let (target_run_id, parent_task_id) = if run_state == "active" {
            (run_id.clone(), Some(settled_task_id.to_string()))
        } else {
            // Preserve the original settled Run as immutable; open a linked follow-up Run
            // preserving the original full objective and pinned repo/commit (R4-07).
            let (new_rid, _) = self.create_run(
                "human",
                &super::contract::CreateRunParams {
                    project_id,
                    base_ref,
                    objective: format!("Revision ({title}): {run_objective}"),
                    lead_agent,
                    policy_ref: None,
                },
                now,
            )?;
            if pinned_root.is_some() || pinned_commit.is_some() {
                self.conn
                    .execute(
                        "UPDATE runs SET pinned_repo_root = ?2, pinned_base_commit = ?3 WHERE id = ?1",
                        params![new_rid, pinned_root, pinned_commit],
                    )
                    .map_err(|e| store_err("copy pinned repo to followup run", e))?;
            }
            (new_rid, None)
        };
        let (followup_id, _, seq) = self.create_task(
            &CreateTaskParams {
                run_id: target_run_id,
                title: format!("Revision: {title}"),
                agent_id,
                parent_task_id,
                depends_on: vec![],
                spec,
                requested_scope: scope,
                branch: Some(format!("{branch}-rev")),
            },
            now,
        )?;
        self.conn
            .execute(
                "INSERT INTO revision_origins(task_id,origin_id) VALUES (?1,?2)",
                params![followup_id, settled_task_id],
            )
            .map_err(|e| store_err("bind revision origin", e))?;
        Ok((followup_id, seq))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::orchestration::contract::CreateRunParams;
    use std::process::Command;

    #[test]
    fn real_git_diff_two_revisions_rename_duplicates_viewed_and_followup_task() {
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
        std::fs::write(repo.join("cb.ts"), "fn a() {\n  return 1;\n}\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "cb.ts"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["commit", "-qm", "base"])
                .status()
                .unwrap()
                .success()
        );
        let base_oid = WorktreeManager::run_safe_git(&repo, &["rev-parse", "HEAD"]).unwrap();

        let mut store = OrchestrationStore::open_in_memory("gen-diff").unwrap();
        let (run_id, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "Diff review test".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .unwrap();
        let (task_id, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id,
                    title: "Fix callback".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: Some("task/cb".into()),
                },
                1_010,
            )
            .unwrap();

        // Revision 1: modify cb.ts
        std::fs::write(
            repo.join("cb.ts"),
            "fn a() {\n  const key = event.id;\n  return ok();\n  middle();\n  return ok();\n}\n",
        )
        .unwrap();
        let snap1 =
            capture_git_diff_snapshot(&mut store, &task_id, &repo, &base_oid, "cb.ts", None, 1_100)
                .unwrap();
        assert!(
            store
                .mark_snapshot_viewed(&snap1.snapshot_id, &snap1.reviewed_blob, 1_110)
                .unwrap()
        );

        // Add 3 annotations: unique line 2 (moves), edited line 1 -> modified, duplicate line 3 ("return ok();").
        for (id, line, body) in [
            ("n-move", 2, "Keep unique key"),
            ("n-dup", 3, "Ambiguous duplicate line"),
            ("n-edit", 4, "Edited middle call"),
        ] {
            store
                .conn
                .execute(
                    "INSERT INTO reviews(id,task_id,snapshot_id,revision,base_blob,reviewed_blob,file_path,side,start_line,end_line,hunk_hash,body,state,created_at)
                     VALUES(?1,?2,?3,1,?4,?5,'cb.ts','modified',?6,?6,'h',?7,'sent',1120)",
                    params![id, task_id, snap1.snapshot_id, snap1.base_blob, snap1.reviewed_blob, line, body],
                )
                .unwrap();
        }

        // Revision 2: rename cb.ts -> callback.ts, insert comment line above, edit middle(), keep duplicate `return ok();`.
        std::fs::remove_file(repo.join("cb.ts")).unwrap();
        std::fs::write(
            repo.join("callback.ts"),
            "// header\nfn a() {\n  const key = event.id;\n  return ok();\n  middleV2();\n  return ok();\n}\n",
        )
        .unwrap();
        let snap2 = capture_git_diff_snapshot(
            &mut store,
            &task_id,
            &repo,
            &base_oid,
            "callback.ts",
            Some("cb.ts"),
            1_200,
        )
        .unwrap();
        assert_ne!(snap2.reviewed_blob, snap1.reviewed_blob);
        // Old blob viewed marker cannot validate against new blob!
        assert_eq!(
            store
                .mark_snapshot_viewed(&snap2.snapshot_id, &snap1.reviewed_blob, 1_210)
                .unwrap_err()
                .code,
            ErrorCode::PreviewStale
        );

        let remap = store
            .remap_reviews_to_snapshot(&task_id, &snap1.snapshot_id, &snap2.snapshot_id, 1_220)
            .unwrap();
        assert_eq!(remap.remapped_ids, vec!["n-move"]);
        assert!(remap.outdated_ids.contains(&"n-dup".to_string()));
        assert!(remap.outdated_ids.contains(&"n-edit".to_string()));

        // Verify unique block moved from line 2 -> line 3 and updated path to callback.ts!
        let (remapped_path, remapped_line): (String, i64) = store
            .conn
            .query_row(
                "SELECT file_path, start_line FROM reviews WHERE id = 'n-move'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(remapped_path, "callback.ts");
        assert_eq!(remapped_line, 3);

        // Settle original task -> follow-up revision task created cleanly.
        let disp = store.claim_next(1_300).unwrap().unwrap();
        store
            .mark_dispatch_active(&disp.dispatch_id, 1_310)
            .unwrap();
        store
            .worker_done(
                &super::super::contract::WorkerDoneParams {
                    task_id: task_id.clone(),
                    dispatch_id: disp.dispatch_id.clone(),
                    revision: "2".into(),
                    outcome: super::super::contract::WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                1_320,
            )
            .unwrap();
        store.confirm_stop(&disp.dispatch_id, 1_330).unwrap();
        let (followup_id, _) = store
            .create_followup_revision_task(&task_id, &snap2.snapshot_id, "batch-1", 1_340)
            .unwrap();
        assert_ne!(followup_id, task_id);
    }
}
