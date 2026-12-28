//! An archived run can release one private undo copy per decision. Commit
//! intent before touching the filesystem. Recovery always needs new consent.
use super::{Identity, Result, Ticket, identity, stale, unknown, valid_name};
use crate::orchestration::{
    retention::document_window,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use candidate::{Copy, Record, records};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use uuid::Uuid;

mod candidate;
#[cfg(test)]
mod tests;

pub(crate) const COMMAND: &str = "orchestration_document_expiry";
const PENDING: &str = "document.expiry.v1.pending";
const LIMIT: usize = 10;
const DAY: i64 = 86_400_000;
const TTL: i64 = 60_000;

fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|value| value.get_version_num() == 4 && value.to_string() == id)
}
fn digest(input: Value) -> String {
    hex::encode(Sha256::digest(input.to_string()))
}
fn intent_key(id: &str) -> String {
    format!("document.expiry.v1.intent.{id}")
}
fn setting(store: &OrchestrationStore, key: &str) -> Result<Option<Value>> {
    let raw = store
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [key], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(|_| stale())?;
    raw.map(|raw| serde_json::from_str(&raw).map_err(|_| stale()))
        .transpose()
}
fn remember(store: &OrchestrationStore, key: &str, value: &Value, now: i64) -> Result<()> {
    store.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
        params![key,value.to_string(),now]).map_err(|_|stale())?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    generation: String,
    run_id: String,
    command: Action,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    Preview {},
    Next {
        preview_id: String,
    },
    Dismiss {
        preview_id: String,
    },
    Apply {
        preview_id: String,
        id: String,
        confirmed: bool,
    },
}

struct Context<'a> {
    profile: &'a Path,
    service: &'a OrchestrationService,
    run: &'a str,
    epoch: u64,
}

struct Window {
    archived: i64,
    days: i64,
    binding: String,
}

struct Intent {
    id: String,
    entry: String,
    after: String,
    binding: String,
    expires: i64,
    fingerprint: String,
}

impl Context<'_> {
    fn current(&self, store: &OrchestrationStore) -> Result<()> {
        if self.service.is_vault_locked()
            || self.service.vault_epoch() != self.epoch
            || self.service.generation() != store.generation()
            || !self.service.is_primary_writer()
        {
            return Err(stale());
        }
        Ok(())
    }

    fn window(&self, store: &OrchestrationStore, now: i64) -> Result<Window> {
        self.current(store)?;
        let (archived, days, revision) = document_window(store, self.run, now)?;
        let binding = digest(json!([
            self.service.instance_id(),
            store.generation(),
            self.epoch,
            self.run,
            archived,
            days,
            revision
        ]));
        Ok(Window {
            archived,
            days,
            binding,
        })
    }

    fn pending(&self, store: &OrchestrationStore, id: &str, now: i64) -> Result<Value> {
        let value = setting(store, PENDING)?.ok_or_else(stale)?;
        if !valid_id(id)
            || value["id"] != id
            || value["binding"] != self.window(store, now)?.binding
            || value["created"].as_i64().is_none_or(|v| v > now)
            || value["expires"]
                .as_i64()
                .is_none_or(|v| v <= now || v > now + TTL)
        {
            return Err(stale());
        }
        Ok(value)
    }

    fn preview(&self, store: &OrchestrationStore, after: &str) -> Result<Value> {
        let now = now_ms();
        let window = self.window(store, now)?;
        let mut rows = records(store, self.run, after)?;
        let more = rows.len() > LIMIT;
        rows.truncate(LIMIT);
        let mut proofs = json!({});
        let mut items = Vec::new();
        for row in &rows {
            self.current(store)?;
            let ticket = row.ticket()?;
            let due = window.due(row)?;
            let copy = if due <= now {
                row.locate(self, store).ok()
            } else {
                None
            };
            let mut item = json!({
                "id":row.id,"taskId":row.task,"eligibleAtMs":due,
                "copy":if ticket.completed {"beforeUndo"}else{"beforeEdit"},
                "state":if due>now {"retained"}else{"blocked"},"bytes":null
            });
            if let Some(copy) = copy {
                proofs[&row.id] = json!(copy.fingerprint);
                item["state"] = json!(copy.state);
                item["bytes"] = json!(copy.bytes);
            }
            items.push(item);
        }
        let next = rows.last().filter(|_| more).map(|r| r.id.as_str());
        let preview = Uuid::new_v4().to_string();
        remember(
            store,
            PENDING,
            &json!({
                "id":preview,"binding":window.binding,"created":now,"expires":now+TTL,"after":after,
                "next":next,"proofs":proofs
            }),
            now,
        )?;
        Ok(
            json!({"status":"preview","previewId":preview,"contentDays":window.days,
            "expiresAtMs":now+TTL,"more":more,"items":items}),
        )
    }

    fn selected(
        &self,
        store: &OrchestrationStore,
        now: i64,
        after: &str,
        id: &str,
    ) -> Result<(Record, Copy)> {
        let window = self.window(store, now)?;
        let record = records(store, self.run, after)?
            .into_iter()
            .take(LIMIT)
            .find(|r| r.id == id)
            .ok_or_else(stale)?;
        if window.due(&record)? > now {
            return Err(stale());
        }
        let copy = record.locate(self, store)?;
        Ok((record, copy))
    }

    fn reserve(&self, store: &OrchestrationStore, preview: &str, id: &str) -> Result<Intent> {
        let now = now_ms();
        let pending = self.pending(store, preview, now)?;
        let after = pending["after"].as_str().ok_or_else(stale)?;
        let proof = pending["proofs"][id].as_str().ok_or_else(stale)?;
        let (_, copy) = self.selected(store, now, after, id)?;
        if copy.fingerprint != proof {
            return Err(stale());
        }
        let intent = Uuid::new_v4().to_string();
        remember(
            store,
            &intent_key(id),
            &json!({"basis":copy.basis,"id":intent}),
            now,
        )?;
        store
            .conn
            .execute("DELETE FROM settings WHERE key=?1", [PENDING])
            .map_err(|_| stale())?;
        Ok(Intent {
            id: intent,
            entry: id.to_owned(),
            after: after.into(),
            expires: pending["expires"].as_i64().ok_or_else(stale)?,
            binding: pending["binding"].as_str().ok_or_else(stale)?.into(),
            fingerprint: copy.fingerprint,
        })
    }

    fn finish(&self, intent: Intent) -> Result<Value> {
        let mut gate = None;
        let outcome = self.service.commit(|store| {
            let now = now_ms();
            if now >= intent.expires || self.window(store, now)?.binding != intent.binding {
                return Err(stale());
            }
            let (record, copy) = self.selected(store, now, &intent.after, &intent.entry)?;
            if copy.intent.as_deref() != Some(&intent.id) || copy.fingerprint != intent.fingerprint
            {
                return Err(stale());
            }
            // Keep the writer and the same Vault epoch through unlink, sync
            // and the transaction commit. A failed commit leaves the durable
            // intent and prior ticket available for a fresh inspection.
            gate = Some(self.service.authority_guard(COMMAND, self.epoch)?);
            if now_ms() >= intent.expires {
                return Err(stale());
            }
            let outcome = copy.apply()?;
            let removed = store
                .conn
                .execute(
                    "DELETE FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3",
                    params![
                        format!("document.undo.v1.{}", record.id),
                        record.raw,
                        record.updated
                    ],
                )
                .map_err(|_| unknown())?;
            if removed != 1
                || store
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key=?1",
                        [intent_key(&record.id)],
                    )
                    .map_err(|_| unknown())?
                    != 1
            {
                return Err(unknown());
            }
            let report = json!({"id":record.id,"status":outcome,"operationId":intent.id});
            store
                .append_event(
                    Some(self.run),
                    self.run,
                    1,
                    "run.document_copy_retired",
                    &report,
                    now,
                )
                .map_err(|_| unknown())?;
            Ok(report)
        });
        drop(gate);
        outcome
    }
}

impl Window {
    fn due(&self, record: &Record) -> Result<i64> {
        self.archived
            .max(record.updated)
            .checked_add(self.days * DAY)
            .ok_or_else(stale)
    }
}

pub(crate) fn execute(
    service: &OrchestrationService,
    window: &str,
    epoch: u64,
    raw: Value,
) -> Result<Value> {
    let Request {
        generation,
        run_id,
        command,
    } = serde_json::from_value(raw).map_err(|_| stale())?;
    if window != "main"
        || run_id.is_empty()
        || run_id.len() > 128
        || generation != service.generation()
    {
        return Err(stale());
    }
    let context = Context {
        profile: service.data_dir().ok_or_else(stale)?,
        service,
        run: &run_id,
        epoch,
    };
    let commit = |f: &mut dyn FnMut(&OrchestrationStore) -> Result<Value>| {
        service.commit_admitted(COMMAND, epoch, |store| f(store))
    };
    let mut result = match command {
        Action::Preview {} => commit(&mut |s| context.preview(s, ""))?,
        Action::Next { preview_id } => commit(&mut |s| {
            let page = context.pending(s, &preview_id, now_ms())?;
            let after = page["next"]
                .as_str()
                .filter(|id| valid_id(id))
                .ok_or_else(stale)?;
            context.preview(s, after)
        })?,
        Action::Dismiss { preview_id } => commit(&mut |s| {
            context.pending(s, &preview_id, now_ms())?;
            s.conn
                .execute("DELETE FROM settings WHERE key=?1", [PENDING])
                .map_err(|_| stale())?;
            Ok(json!({"status":"dismissed","previewId":preview_id}))
        })?,
        Action::Apply {
            preview_id,
            id,
            confirmed: true,
        } if valid_id(&id) => {
            let intent = service
                .commit_admitted(COMMAND, epoch, |s| context.reserve(s, &preview_id, &id))?;
            let mut report = context.finish(intent)?;
            report["previewId"] = json!(preview_id);
            report
        }
        _ => return Err(stale()),
    };
    let _guard = service.authority_guard(COMMAND, epoch)?;
    result["generation"] = json!(generation);
    result["runId"] = json!(run_id);
    Ok(result)
}
