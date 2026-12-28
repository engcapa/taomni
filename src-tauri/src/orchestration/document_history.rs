//! Local human review of worker edits. Never infer a worker grant from the
//! stored binding or return it, file content, private filenames or full paths.
use super::{Result, Ticket, stale, status};
use crate::orchestration::service::OrchestrationService;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) const COMMAND: &str = "orchestration_document_history";
const LIMIT: usize = 10;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Location {
    pub(super) generation: String,
    pub(super) dispatch: String,
    pub(super) relative: String,
    pub(super) binding: String,
    pub(super) created: i64,
}

pub(crate) fn read(
    service: &OrchestrationService,
    window: &str,
    epoch: u64,
    generation: &str,
    task: &str,
) -> Result<Value> {
    if window != "main"
        || generation != service.generation()
        || !service.is_primary_writer()
        || task.is_empty()
        || task.len() > 256
    {
        return Err(stale());
    }
    let profile = service.data_dir().ok_or_else(stale)?;
    let store = service.store_guard()?;
    if generation != store.generation() || service.is_vault_locked() {
        return Err(stale());
    }
    let mut items = Vec::new();
    let mut more = false;
    {
        // Old tickets lack a verified dispatch and relative path. They remain
        // accessible only by the original grant, never guessed from a digest.
        let mut query = store.conn.prepare(
            "SELECT s.key, s.value_json,
              (SELECT w.worktree_path FROM worktrees w
               WHERE w.owner_dispatch_id=d.id AND w.task_id=d.task_id AND w.run_id=t.run_id
               GROUP BY w.owner_dispatch_id HAVING COUNT(*)=1)
             FROM settings s JOIN dispatches d ON d.id=json_extract(s.value_json,'$.history.dispatch')
             JOIN tasks t ON t.id=d.task_id JOIN runs r ON r.id=t.run_id
             WHERE s.key GLOB 'document.undo.v1.*' AND d.task_id=?1
              AND r.coordinator_principal='desktop-human' AND r.state!='frozen'
              AND json_extract(s.value_json,'$.history.generation')=?2
             ORDER BY json_extract(s.value_json,'$.history.created') DESC,s.key LIMIT ?3",
        ).map_err(|_|stale())?;
        let rows = query
            .query_map(params![task, generation, LIMIT as i64 + 1], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|_| stale())?;
        for row in rows {
            if items.len() == LIMIT {
                more = true;
                break;
            }
            if service.is_vault_locked() || service.vault_epoch() != epoch {
                return Err(stale());
            }
            let (key, raw, root) = row.map_err(|_| stale())?;
            let id = Uuid::parse_str(key.strip_prefix("document.undo.v1.").ok_or_else(stale)?)
                .map_err(|_| stale())?;
            let ticket: Ticket = serde_json::from_str(&raw).map_err(|_| stale())?;
            let loc = ticket.history.ok_or_else(stale)?;
            if loc.relative.is_empty()
                || loc.relative.len() > 4096
                || loc.relative.chars().any(char::is_control)
                || std::path::Path::new(&loc.relative)
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err(stale());
            }
            let args = json!({"action":"document.edit","path":loc.relative,"worktreeRoot":root,
                "undoId":id.to_string(),"expectedSha256":ticket.written.digest,
                "restoreSha256":ticket.saved.digest,"undoStatus":true});
            let observed = status(&store, profile, &args, &loc.binding)
                .unwrap_or_else(|_| json!({"undoStatus":"unknown"}));
            items.push(
                json!({"id":id.to_string(),"path":loc.relative,"createdAtMs":loc.created,
                "state":observed["undoStatus"]}),
            );
        }
    }
    drop(store);
    let _authority = service.authority_guard(COMMAND, epoch)?;
    Ok(json!({"generation":generation,"taskId":task,"items":items,"more":more,"readOnly":true}))
}
