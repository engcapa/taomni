//! Use the ordinary Notes creator and archive action. No full-content
//! update, delete, tag creation, task edit or link following is available.
use super::*;
use crate::notes::db::{self, CreateNoteInput, NoteItem};
use rusqlite::{OptionalExtension, params};

struct Saved {
    note: String,
    tag: String,
    binding: String,
    touched: bool,
    archived: Option<String>,
    archive_binding: Option<String>,
}

fn saved(conn: &Connection, id: &str) -> Result<Option<Saved>> {
    conn.query_row(
        "SELECT note_id, tag_id, binding, touched, archive_id, archive_binding
         FROM note_owner_copies WHERE operation_id=?1",
        [id],
        |r| {
            Ok(Saved {
                note: r.get(0)?,
                tag: r.get(1)?,
                binding: r.get(2)?,
                touched: r.get(3)?,
                archived: r.get(4)?,
                archive_binding: r.get(5)?,
            })
        },
    )
    .optional()
    .map_err(|_| denied())
}

pub(super) fn plain(db: &Database, id: &str, tag: &str, archived: bool) -> Result<NoteItem> {
    let eligible: bool = db
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM notes n WHERE n.id=?1
         AND ((n.archived_at IS NOT NULL)=?3)
         AND n.completed_at IS NULL AND n.pinned=0 AND n.priority=0 AND n.color IS NULL
         AND n.source_tab_id IS NULL AND n.source_session_id IS NULL
         AND n.source_title IS NULL AND n.source_uri IS NULL
         AND n.due_at IS NULL AND n.reminder_at IS NULL AND n.repeat_rule IS NULL
         AND n.created_at>0 AND length(CAST(n.title AS BLOB))<=256
         AND length(CAST(n.body AS BLOB))<=16384
         AND NOT EXISTS(SELECT 1 FROM note_steps WHERE note_id=?1)
         AND NOT EXISTS(SELECT 1 FROM note_alert_events WHERE note_id=?1)
         AND (SELECT count(*) FROM note_tag_links WHERE note_id=?1)=1
         AND EXISTS(SELECT 1 FROM note_tag_links l JOIN note_tags t ON t.id=l.tag_id
             WHERE l.note_id=?1 AND t.id=?2 AND t.name='agent-public' COLLATE BINARY))",
            params![id, tag, archived],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if !eligible || !uuid(id) || !uuid(tag) {
        return Err(denied());
    }
    let item = db::get_note(&db.conn, id)
        .map_err(|_| denied())?
        .ok_or_else(denied)?;
    if item.id != id
        || item.tags.len() != 1
        || item.tags[0].id != tag
        || item.tags[0].name != "agent-public"
    {
        return Err(denied());
    }
    Ok(item)
}

pub(super) fn state(
    db: &Database,
    store: &OrchestrationStore,
    grant: &Grant,
) -> Result<&'static str> {
    let Some(record) = saved(&db.conn, &grant.created_by)? else {
        // An Agent authorization alone cannot establish an effect.
        return Ok("unverified");
    };
    let source = Grant::load(store, &db.scope, &grant.created_by)?;
    if !source.creates() || source.binding()? != record.binding {
        return Ok("unverified");
    }
    if let Some(undo) = &record.archived {
        if !grant.creates() && grant.operation != *undo {
            return Ok("unverified");
        }
        let archived = Grant::load(store, &db.scope, undo)?;
        if !record.touched
            || archived.creates()
            || archived.created_by != source.operation
            || archived.at < source.at
            || Some(archived.binding()?) != record.archive_binding
        {
            return Ok("unverified");
        }
        // This is a historical result. The ordinary Notes editor may
        // subsequently restore or remove an archived item.
        return Ok("archived");
    }
    if !grant.creates() || record.archive_binding.is_some() {
        return Ok("unverified");
    }
    if record.touched {
        return Ok("changed");
    }
    let note = plain(db, &record.note, &record.tag, false)?;
    Ok(if grant.matches(&note)? {
        "created"
    } else {
        "changed"
    })
}

pub(super) fn original(ctx: &Context<'_>, db: &Database, id: &str) -> Result<(Grant, NoteItem)> {
    let store = ctx.owner.store_guard()?;
    let source = Grant::load(&store, &db.scope, id)?;
    if !source.creates() || state(db, &store, &source)? != "created" {
        return Err(denied());
    }
    let record = saved(&db.conn, id)?.ok_or_else(denied)?;
    let note = plain(db, &record.note, &record.tag, false)?;
    if record.touched
        || record.archived.is_some()
        || !source.matches(&note)?
        || !source::writable(&note.title, &note.body, ctx.epoch)
    {
        return Err(denied());
    }
    Ok((source, note))
}

fn create(plan: &Plan, text: &Text, tag: &str) -> Result<(Grant, String)> {
    let db = &plan.db;
    if db.tag(&text.title)? != tag || !source::writable(&text.title, &text.body, plan.epoch) {
        return Err(denied());
    }
    let note = db::create_note(
        &db.conn,
        &CreateNoteInput {
            title: Some(text.title.to_string()),
            body: Some(text.body.to_string()),
            tag_ids: Some(vec![tag.to_owned()]),
            ..Default::default()
        },
    )
    .map_err(|_| denied())?;
    let current = plain(db, &note.id, tag, false)?;
    if current.title != text.title.as_str()
        || current.body != text.body.as_str()
        || current.created_at != current.updated_at
    {
        return Err(denied());
    }
    let grant = Grant::new(plan, &current)?;
    if db
        .conn
        .execute(
            "INSERT INTO note_owner_copies(operation_id,note_id,tag_id,binding)
         VALUES(?1,?2,?3,?4)",
            params![plan.operation, current.id, tag, grant.binding()?],
        )
        .map_err(|_| denied())?
        != 1
    {
        return Err(denied());
    }
    Ok((grant, current.id))
}

fn archive(ctx: &Context<'_>, plan: &Plan, prior: &Grant, id: &str) -> Result<(Grant, String)> {
    let (source, old) = original(ctx, &plan.db, &plan.created_by)?;
    if source != *prior || old.id != id {
        return Err(denied());
    }
    let conn = &plan.db.conn;
    let archived = db::archive_note(conn, id, true)
        .map_err(|_| denied())?
        .ok_or_else(denied)?;
    let current = plain(&plan.db, id, &old.tags[0].id, true)?;
    if current.title != old.title
        || current.body != old.body
        || current.created_at != old.created_at
        || current.archived_at.is_none()
        || current.archived_at != archived.archived_at
    {
        return Err(denied());
    }
    let grant = Grant::new(plan, &current)?;
    if grant.at < source.at
        || conn
            .execute(
                "UPDATE note_owner_copies SET archive_id=?1,archive_binding=?2
         WHERE operation_id=?3 AND note_id=?4 AND binding=?5 AND touched=1 AND archive_id IS NULL",
                params![
                    plan.operation,
                    grant.binding()?,
                    source.operation,
                    id,
                    source.binding()?
                ],
            )
            .map_err(|_| denied())?
            != 1
    {
        return Err(denied());
    }
    Ok((grant, current.id))
}

pub(super) fn stage(ctx: &Context<'_>, plan: &Plan) -> Result<(Grant, String)> {
    if plan.db.conn.is_autocommit() {
        return Err(denied());
    }
    match &plan.intent {
        Intent::Create(text, tag) => create(plan, text, tag),
        Intent::Archive(source, note) => archive(ctx, plan, source, note),
    }
}

pub(super) fn verify(
    plan: &Plan,
    store: &OrchestrationStore,
    grant: &Grant,
    note: &str,
) -> Result<()> {
    grant.require(store, &plan.db.scope)?;
    let saved = saved(&plan.db.conn, &plan.created_by)?.ok_or_else(denied)?;
    let expected = if grant.creates() {
        "created"
    } else {
        "archived"
    };
    if saved.note != note
        || state(&plan.db, store, grant)? != expected
        || !grant.matches(&plain(&plan.db, note, &saved.tag, !grant.creates())?)?
    {
        return Err(denied());
    }
    Ok(())
}
