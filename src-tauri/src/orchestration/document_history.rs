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

    let store = service.store_guard()?;
    if generation != store.generation()
        || service.is_vault_locked()
        || service.vault_epoch() != epoch
    {
        return Err(stale());
    }
    let result = report(service, &store, epoch, generation, task)?;
    drop(store);
    let _authority = service.authority_guard(COMMAND, epoch)?;
    Ok(result)
}

fn report(
    service: &OrchestrationService,
    store: &crate::orchestration::store::OrchestrationStore,
    epoch: u64,
    generation: &str,
    task: &str,
) -> Result<Value> {
    let profile = service.data_dir().ok_or_else(stale)?;
    let mut items = Vec::new();
    let mut more = false;
    {
        // Old tickets lack a verified dispatch and relative path. They remain
        // accessible only by the original grant, never guessed from a digest.
        let mut query = store.conn.prepare(
            "SELECT s.key, s.value_json, s.updated_at,
              (SELECT w.worktree_path FROM worktrees w
               WHERE w.owner_dispatch_id=d.id AND w.task_id=d.task_id AND w.run_id=t.run_id
               GROUP BY w.owner_dispatch_id HAVING COUNT(*)=1),
              r.state='active' AND d.state='settled' AND d.settled_at IS NOT NULL AND d.slot_held=0
               AND NOT EXISTS (SELECT 1 FROM dispatches other WHERE other.task_id=d.task_id
                               AND other.attempt_seq>d.attempt_seq)
               AND EXISTS (SELECT 1 FROM worktrees w WHERE w.owner_dispatch_id=d.id
                    AND w.task_id=t.id AND w.run_id=r.id AND w.quarantined=0
                    AND NOT EXISTS (SELECT 1 FROM settings q WHERE q.key='worktree.cleanup.v1.'||w.id))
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
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, bool>(4)?,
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
            let (key, raw, revision, root, eligible) = row.map_err(|_| stale())?;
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
            let observed = status(store, profile, &args, &loc.binding)
                .unwrap_or_else(|_| json!({"undoStatus":"unknown"}));
            let review = if eligible
                && matches!(
                    observed["undoStatus"].as_str(),
                    Some("staged" | "published_unrecorded")
                ) {
                use sha2::{Digest, Sha256};
                let material = json!([
                    service.instance_id(),
                    generation,
                    epoch,
                    task,
                    key,
                    raw,
                    revision,
                    root,
                    observed
                ]);
                Some(hex::encode(Sha256::digest(material.to_string())))
            } else {
                None
            };
            items.push(
                json!({"id":id.to_string(),"path":loc.relative,"createdAtMs":loc.created,
                "state":observed["undoStatus"],"review":review}),
            );
        }
    }
    Ok(json!({"generation":generation,"taskId":task,"items":items,"more":more,"readOnly":true}))
}

pub(crate) const REPAIR: &str = "orchestration_document_recover";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Decision {
    generation: String,
    task_id: String,
    id: String,
    state: String,
    review: String,
    confirmed: bool,
}

pub(crate) fn recover(
    service: &OrchestrationService,
    window: &str,
    epoch: u64,
    decision: Decision,
) -> Result<Value> {
    if window != "main"
        || !decision.confirmed
        || !service.is_primary_writer()
        || decision.generation != service.generation()
        || service.is_vault_locked()
        || service.vault_epoch() != epoch
        || decision.task_id.is_empty()
        || decision.task_id.len() > 256
        || decision.id.len() != 36
        || decision.review.len() != 64
        || !matches!(decision.state.as_str(), "staged" | "published_unrecorded")
    {
        return Err(stale());
    }
    let profile = service.data_dir().ok_or_else(stale)?;
    let mut guard = None;
    let value = service.commit(|store| {
        if store.generation() != decision.generation {
            return Err(stale());
        }
        let fresh = report(
            service,
            store,
            epoch,
            &decision.generation,
            &decision.task_id,
        )?;
        let reviewed = fresh["items"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row["id"] == decision.id
                    && row["state"] == decision.state
                    && row["review"] == decision.review
            })
        });
        if !reviewed {
            return Err(stale());
        }
        // Hold through the effect and SQLite commit. If publication succeeded
        // but the commit failed, only a new inspection can authorize recovery.
        guard = Some(service.authority_guard(REPAIR, epoch)?);
        apply_decision(store, profile, &decision)
    });
    drop(guard);
    let _release = service.authority_guard(REPAIR, epoch)?;
    value
}

fn apply_decision(
    store: &mut crate::orchestration::store::OrchestrationStore,
    profile: &std::path::Path,
    decision: &Decision,
) -> Result<Value> {
    let id = Uuid::parse_str(&decision.id).map_err(|_| stale())?;
    let key = format!("document.undo.v1.{id}");
    let (raw, root): (String, String) = store
        .conn
        .query_row(
            "SELECT s.value_json, w.worktree_path FROM settings s
         JOIN worktrees w ON w.owner_dispatch_id=json_extract(s.value_json,'$.history.dispatch')
         JOIN tasks t ON t.id=w.task_id AND t.run_id=w.run_id
         WHERE s.key=?1 AND w.task_id=?2",
            params![key, decision.task_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| stale())?;
    let mut ticket: Ticket = serde_json::from_str(&raw).map_err(|_| stale())?;
    let loc = ticket.history.as_ref().ok_or_else(stale)?;
    let args = json!({
        "action": "document.edit",
        "path": loc.relative,
        "worktreeRoot": root,
        "undoId": decision.id,
        "expectedSha256": ticket.written.digest,
        "restoreSha256": ticket.saved.digest,
        "undoStatus": true
    });
    if status(store, profile, &args, &loc.binding)?["undoStatus"] != decision.state {
        return Err(stale());
    }
    let binding = loc.binding.clone();
    let result = repair(profile, &args, &binding, &mut ticket, id, &decision.state)?;
    let now = crate::orchestration::store::now_ms();
    let changed = store
        .conn
        .execute(
            "UPDATE settings SET value_json=?2, updated_at=MAX(?3,updated_at+1) WHERE key=?1 AND value_json=?4",
            params![key, json!(ticket).to_string(), now, raw],
        )
        .map_err(|_| super::unknown())?;
    if changed != 1 || status(store, profile, &args, &binding)?["undoStatus"] != result {
        return Err(super::unknown());
    }
    let reply = json!({
        "id": decision.id,
        "taskId": decision.task_id,
        "generation": decision.generation,
        "previous": decision.state,
        "state": result
    });
    store
        .append_event(
            None,
            &decision.task_id,
            1,
            "document.recovered",
            &reply,
            now,
        )
        .map_err(|_| super::unknown())?;
    Ok(reply)
}

fn repair(
    profile: &std::path::Path,
    args: &Value,
    binding: &str,
    ticket: &mut Ticket,
    id: Uuid,
    state: &str,
) -> Result<&'static str> {
    let t = super::target(profile, args, binding)?;
    if t.scope != ticket.scope || ticket.completed {
        return Err(stale());
    }
    let held = format!(".taomni-recover-{id}");
    if super::identity(&t.vault, &held)? != ticket.written {
        return Err(stale());
    }
    match state {
        "staged" => {
            // Cancel the interrupted undo by returning the edited version
            // to its empty original name. Never replace a newly created leaf.
            if super::identity(&t.vault, &ticket.name)? != ticket.saved
                || !t.parent.absent_leaf_exact_unix(&t.leaf).unwrap_or(false)
            {
                return Err(stale());
            }
            t.vault
                .rename_into(&held, &t.parent, &t.leaf)
                .map_err(|_| super::unknown())?;
            if super::identity(&t.parent, &t.leaf).map_err(|_| super::unknown())? != ticket.written
            {
                return Err(super::unknown());
            }
            Ok("ready")
        }
        "published_unrecorded" => {
            let live = super::identity(&t.parent, &t.leaf)?;
            if live.file != ticket.saved.file
                || live.digest != ticket.saved.digest
                || live.mode != ticket.written.mode
                || !t
                    .vault
                    .absent_leaf_exact_unix(&ticket.name)
                    .unwrap_or(false)
            {
                return Err(stale());
            }
            ticket.saved = live;
            ticket.completed = true;
            Ok("restored")
        }
        _ => Err(stale()),
    }
}

#[cfg(test)]
#[path = "document_recovery_tests.rs"]
mod tests;
