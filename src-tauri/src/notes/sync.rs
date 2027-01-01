//! Migration is a snapshot of committed rows, including writes from commands,
//! AI/undo and other windows. Never export the DB, local sources or reminders.
use super::db;
use rusqlite::{Connection, params};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use taomni_sync::{Action, Document, Fields, Key, Kind, Outcome, Replica, Result};

mod tags;
#[cfg(test)]
mod tests;

struct Notes;

pub(crate) fn execute(db: &mut Connection, key: &Key, action: Action) -> Result<Outcome> {
    if key.kind != Kind::Notes {
        return Err("INVALID".into());
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(io)?;
    let out = taomni_sync::run(&Notes, &tx, key, action)?;
    tx.commit().map_err(io)?;
    Ok(out)
}

fn io(_: rusqlite::Error) -> String {
    "LOCAL_IO".into()
}
fn encode<T: Serialize>(item: T) -> Result<String> {
    serde_json::to_string(&item).map_err(|_| "INTEGRITY".into())
}
fn decode<T: DeserializeOwned>(fields: &Fields, name: &str) -> Result<T> {
    serde_json::from_str(fields.get(name).ok_or("INTEGRITY")?).map_err(|_| "INTEGRITY".into())
}

fn valid(id: &str) -> Result<&str> {
    if id.is_empty() || id.len() > 128 || id.contains(':') || id.chars().any(char::is_control) {
        return Err("INTEGRITY".into());
    }
    Ok(id)
}

fn row(item: &db::NoteItem) -> Result<Fields> {
    Ok(Fields::from([
        ("title".into(), item.title.clone()),
        ("body".into(), item.body.clone()),
        ("completed".into(), encode(item.completed_at)?),
        ("pinned".into(), encode(item.pinned)?),
        ("archived".into(), encode(item.archived_at)?),
        ("color".into(), encode(&item.color)?),
        ("priority".into(), encode(item.priority)?),
        ("created".into(), encode(item.created_at)?),
        (
            "schedule".into(),
            encode((item.due_at, item.reminder_at, &item.repeat_rule))?,
        ),
        ("steps".into(), encode(&item.steps)?),
    ]))
}

type Schedule = (Option<i64>, Option<i64>, Option<String>);
fn update(db: &Connection, id: &str, old: Option<&Fields>, fields: &Fields) -> Result<()> {
    let (due, reminder, repeat): Schedule = decode(fields, "schedule")?;
    let completed: Option<i64> = decode(fields, "completed")?;
    let pinned: bool = decode(fields, "pinned")?;
    let archived: Option<i64> = decode(fields, "archived")?;
    let priority: i64 = decode(fields, "priority")?;
    let color: Option<String> = decode(fields, "color")?;
    let created: i64 = decode(fields, "created")?;
    let title = fields.get("title").ok_or("INTEGRITY")?;
    let body = fields.get("body").ok_or("INTEGRITY")?;
    let steps: Vec<db::NoteStep> = decode(fields, "steps")?;
    if fields.len() != 10 || !(0..=3).contains(&priority) {
        return Err("INTEGRITY".into());
    }
    db.execute("INSERT INTO notes(id,title,body,completed_at,pinned,archived_at,color,priority,
    due_at,reminder_at,repeat_rule,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)
    ON CONFLICT(id) DO UPDATE SET title=excluded.title,body=excluded.body,
    completed_at=excluded.completed_at,pinned=excluded.pinned,archived_at=excluded.archived_at,
    color=excluded.color,priority=excluded.priority,due_at=excluded.due_at,reminder_at=excluded.reminder_at,
    repeat_rule=excluded.repeat_rule,created_at=excluded.created_at,updated_at=excluded.updated_at",
    params![id,title,body,completed,pinned,archived,color,priority,due,reminder,repeat,created,db::now()]).map_err(io)?;
    if old.is_some_and(|o| {
        ["completed", "archived", "schedule"]
            .iter()
            .any(|k| o.get(*k) != fields.get(*k))
    }) {
        db.execute("DELETE FROM note_alert_events WHERE note_id=?", [id])
            .map_err(io)?;
    }
    if old.is_none_or(|o| o.get("steps") != fields.get("steps")) {
        db.execute("DELETE FROM note_steps WHERE note_id=?", [id])
            .map_err(io)?;
        for step in steps {
            if step.note_id != id {
                return Err("INTEGRITY".into());
            }
            db.execute("INSERT INTO note_steps(id,note_id,title,completed_at,sort_order,created_at,updated_at)
            VALUES(?,?,?,?,?,?,?)",params![valid(&step.id)?,id,step.title,step.completed_at,step.sort_order,step.created_at,step.updated_at]).map_err(io)?;
        }
    }
    Ok(())
}

impl Replica for Notes {
    fn read(&self, conn: &Connection, key: &Key) -> Result<Document> {
        let mut doc = Document::new();
        let aliases = tags::read(conn, key, &mut doc)?;
        let mut stmt = conn.prepare("SELECT id FROM notes").map_err(io)?;
        let ids = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(io)?;
        for id in ids {
            let id = id.map_err(io)?;
            let note = db::get_note(conn, &id).map_err(io)?.ok_or("INTEGRITY")?;
            doc.insert(format!("n:{}", valid(&id)?), row(&note)?);
            for tag in note.tags {
                let rep = aliases.get(&tag.id).unwrap_or(&tag.id);
                doc.insert(
                    format!("l:{id}:{rep}"),
                    Fields::from([("linked".into(), "1".into())]),
                );
            }
        }
        Ok(doc)
    }
    fn normalize(&self, doc: &mut Document) -> Result<()> {
        tags::normalize(doc)
    }
    fn count(&self, doc: &Document) -> usize {
        doc.keys().filter(|k| k.starts_with("n:")).count()
    }
    fn write(
        &self,
        conn: &Connection,
        key: &Key,
        before: &Document,
        after: &Document,
    ) -> Result<Vec<String>> {
        let mut changed = BTreeSet::new();
        for k in before.keys() {
            if let Some(id) = k.strip_prefix("n:")
                && !after.contains_key(k)
            {
                db::delete_note(conn, id).map_err(io)?;
                changed.insert(id.into());
            }
        }
        for (k, fields) in after {
            if let Some(id) = k.strip_prefix("n:")
                && before.get(k) != Some(fields)
            {
                update(conn, valid(id)?, before.get(k), fields)?;
                changed.insert(id.into());
            }
        }
        tags::apply(conn, key, before, after, &mut changed)?;
        // No checkpoint may advance past an unrepresentable change.
        if self.read(conn, key)? != *after {
            return Err("INTEGRITY".into());
        }
        Ok(changed.into_iter().collect())
    }
    fn describe(&self, id: &str, f: &Fields, field: &str, value: &str) -> Result<(String, String)> {
        let title = f
            .get("title")
            .or_else(|| f.get("name"))
            .cloned()
            .unwrap_or_else(|| id.into());
        if !matches!(
            field,
            "title"
                | "name"
                | "body"
                | "color"
                | "completed"
                | "archived"
                | "pinned"
                | "schedule"
                | "priority"
                | "created"
                | "steps"
                | "$live"
        ) {
            return Err("INTEGRITY".into());
        }
        Ok((title, value.into()))
    }
}
