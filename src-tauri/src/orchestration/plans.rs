//! Atomic plan creation and the durable review mailbox for saved plans.
use super::contract::{
    CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError, SendMailParams,
};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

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
        let (run_id, mut seq) = self.create_run(subject, input, now)?;
        let mut ids = Vec::<String>::new();
        let objective: String = input.objective.trim().chars().take(48).collect();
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
        for (phase, title) in steps {
            let params = CreateTaskParams {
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
                spec: json!({"phase":phase}),
                requested_scope: vec!["worktree:read".into()],
            };
            let (id, _, watermark) = self.create_task(&params, now)?;
            ids.push(id);
            seq = watermark;
        }
        Ok((run_id, ids.remove(0), seq))
    }

    pub(crate) fn project_reviews(&self, tasks: &mut Value) -> Result<Value> {
        if let Some(rows) = tasks.as_array_mut() {
            for row in rows {
                row["review"] = review(row);
            }
        }
        let mut stmt=self.conn.prepare("SELECT id,task_id,snapshot_id,file_path,start_line,end_line,body,state FROM reviews ORDER BY created_at,rowid")
            .map_err(|e|store_err("read annotations",e))?;
        let rows=stmt.query_map([],|r|Ok(json!({
            "id":r.get::<_,String>(0)?,"taskId":r.get::<_,String>(1)?,"snapshotId":r.get::<_,String>(2)?,
            "filePath":r.get::<_,String>(3)?,"startLine":r.get::<_,i64>(4)?,"endLine":r.get::<_,i64>(5)?,
            "body":r.get::<_,String>(6)?,"status":r.get::<_,String>(7)?
        }))).and_then(|rows|rows.collect::<rusqlite::Result<Vec<_>>>()).map_err(|e|store_err("annotation rows",e))?;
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
        let doc = review(task);
        let snapshot = doc["id"].as_str().ok_or_else(stale)?;
        if p["snapshotId"] != snapshot {
            return Err(stale());
        }
        match cmd {
            "review.annotate" => {
                let note: Note = serde_json::from_value(p.clone()).map_err(|_| stale())?;
                let max = doc["lines"].as_array().ok_or_else(stale)?.len() as i64;
                if note.task_id != task_id
                    || note.snapshot_id != snapshot
                    || note.start_line < 1
                    || note.end_line < note.start_line
                    || note.end_line > max
                    || note.body.trim().is_empty()
                    || note.body.len() > 8192
                {
                    return Err(stale());
                }
                self.conn.execute("INSERT INTO reviews(id,task_id,snapshot_id,revision,base_blob,reviewed_blob,file_path,side,start_line,end_line,hunk_hash,body,state,created_at)
                VALUES(?1,?2,?3,1,?3,?3,'plan.json','right',?4,?5,?3,?6,'draft',?7)",params![note.id,task_id,snapshot,note.start_line,note.end_line,note.body,now]).map_err(|e|store_err("insert review",e))?;
            }
            "review.send" => {
                let batch = Uuid::new_v4().to_string();
                let ids = p["ids"]
                    .as_array()
                    .filter(|v| !v.is_empty() && v.len() <= 256)
                    .ok_or_else(stale)?;
                for id in ids {
                    let count=self.conn.execute("UPDATE reviews SET batch_id=?1,state='sent' WHERE id=?2 AND task_id=?3 AND snapshot_id=?4 AND state='draft'",
                        params![batch,id.as_str().ok_or_else(stale)?,task_id,snapshot]).map_err(|e|store_err("send review",e))?;
                    if count != 1 {
                        return Err(stale());
                    }
                }
                self.send_mail(
                    subject,
                    &SendMailParams {
                        run_id: run.into(),
                        mailbox_id: task_id.into(),
                        recipients: vec![task_id.into()],
                        message_type: "plan.review".into(),
                        body: json!({"batchId":batch,"snapshotId":snapshot,"ids":ids}).to_string(),
                        reply_to: None,
                    },
                    now,
                )?;
            }
            "review.discard" => {
                let count = self.conn.execute(
                    "DELETE FROM reviews WHERE id=?1 AND task_id=?2 AND snapshot_id=?3 AND state='draft'",
                    params![p["id"].as_str().ok_or_else(stale)?, task_id, snapshot]
                ).map_err(|e| store_err("discard draft", e))?;
                if count != 1 {
                    return Err(stale());
                }
            }
            "review.resolve" => {
                let count=self.conn.execute("UPDATE reviews SET state='resolved' WHERE id=?1 AND task_id=?2 AND snapshot_id=?3 AND state='sent'",
                    params![p["id"].as_str().ok_or_else(stale)?,task_id,snapshot]).map_err(|e|store_err("resolve review",e))?;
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
