//! Bind a version to the original owner creation, never a note ID from
//! the caller. Only after the owner opts into reading may we load text.
use super::ledger::{Decision, Record};
use super::*;
use rusqlite::{OptionalExtension, params};
use zeroize::Zeroize;

struct Witness {
    note: String,
    tag: String,
    root: String,
    touched: bool,
    archived: bool,
    current: Option<String>,
    binding: Option<String>,
    open: bool,
    has_backup: bool,
}

fn witness(db: &Database, operation: &str) -> Result<Option<Witness>> {
    db.conn.query_row(
        "SELECT note_id,tag_id,binding,touched,archive_id IS NOT NULL OR archive_binding IS NOT NULL,
            revision_id,revision_binding,revision_open,revision_body IS NOT NULL
         FROM note_owner_copies WHERE operation_id=?1",
        [operation],|r|Ok(Witness{
            note:r.get(0)?,tag:r.get(1)?,root:r.get(2)?,touched:r.get(3)?,archived:r.get(4)?,
            current:r.get(5)?,binding:r.get(6)?,open:r.get(7)?,has_backup:r.get(8)?,
        })
    ).optional().map_err(|_|denied())
}

fn source_binding(
    store: &OrchestrationStore,
    db: &Database,
    decision: &Decision,
) -> Result<String> {
    let source = Decision::load(store, &db.scope, decision.created_by())?;
    if !matches!(&source,Decision::Original(g) if g.creates()) || source.at() > decision.at() {
        return Err(denied());
    }
    source.binding()
}

fn validate(
    store: &OrchestrationStore,
    db: &Database,
    decision: &Decision,
    w: &Witness,
) -> Result<&'static str> {
    if w.root != source_binding(store, db, decision)? || !uuid(&w.note) || !uuid(&w.tag) {
        return Err(denied());
    }
    if w.archived {
        return Ok("retired");
    }
    match decision {
        Decision::Original(g) => {
            if !g.creates() {
                return Ok("unverified");
            }
            if w.touched {
                return Ok("retired");
            }
            if w.open || w.current.is_some() || w.binding.is_some() || w.has_backup {
                return Err(denied());
            }
        }
        Decision::Revision(r) => {
            if !w.touched || w.current.as_deref() != Some(r.operation.as_str()) {
                // Could be an authorization alone, or an older decision.
                return Ok("unverified");
            }
            if !w.open {
                return Ok("retired");
            }
            if w.binding.as_deref() != Some(r.binding()?.as_str())
                || r.root_binding != w.root
                || w.has_backup != decision.has_copies()
            {
                return Err(denied());
            }
            // Recheck each approved predecessor all the way back to
            // the creation. Do not turn a missing historical audit into
            // a new root. Bound the work on the Agent store as well.
            let mut seen = std::collections::BTreeSet::new();
            let started = Instant::now();
            let mut cursor = r.clone();
            loop {
                if started.elapsed() >= Duration::from_millis(500)
                    || !seen.insert(cursor.operation.clone())
                    || cursor.root_binding != w.root
                {
                    return Err(denied());
                }
                let prior = Decision::load(store, &db.scope, &cursor.prior)?;
                predecessors::link(&cursor, &prior)?;
                if prior.at() > cursor.at
                    || prior.binding()? != cursor.prior_binding
                    || prior.created_by() != decision.created_by()
                    || (cursor.mode == Mode::Undo && !prior.can_undo())
                    || (cursor.mode == Mode::Redo && prior.redo_depth() == 0)
                {
                    return Err(denied());
                }
                match prior {
                    Decision::Original(g) if g.creates() => break,
                    Decision::Revision(r) => cursor = r,
                    _ => return Err(denied()),
                }
            }
        }
    }
    Ok("reviewable")
}

pub(super) fn status(
    db: &Database,
    store: &OrchestrationStore,
    decision: &Decision,
) -> Result<&'static str> {
    let Some(w) = witness(db, decision.created_by())? else {
        return Ok("unverified");
    };
    validate(store, db, decision, &w)
}

pub(super) struct Current {
    pub note: NoteItem,
    pub decision: Decision,
    pub root_binding: String,
    pub copies: predecessors::Copies,
}
impl Drop for Current {
    fn drop(&mut self) {
        self.note.title.zeroize();
        self.note.body.zeroize();
    }
}

pub(super) fn read(
    db: &Database,
    store: &OrchestrationStore,
    id: &str,
    epoch: u64,
    edition: Edition,
) -> Result<Current> {
    let decision = Decision::load(store, &db.scope, id)?;
    if (edition == Edition::Single && decision.tracked())
        || (edition != Edition::Timeline && decision.timeline())
    {
        return Err(denied());
    }
    let w = witness(db, decision.created_by())?.ok_or_else(denied)?;
    if validate(store, db, &decision, &w)? != "reviewable" {
        return Err(denied());
    }
    let note = effect::plain(db, &w.note, &w.tag, false)?;
    if !decision.matches(&note)?
        || !source::writable(&note.title, &note.body, epoch)
        || note.updated_at <= 0
    {
        return Err(denied());
    }
    // Reject an ambiguous public label or duplicate title, including
    // differently cased aliases and archived notes.
    let exact: bool = db
        .conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM note_tags WHERE name='agent-public' COLLATE NOCASE)=1
             AND (SELECT COUNT(*) FROM notes WHERE title=?1 COLLATE NOCASE)=1",
            [&note.title],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if !exact {
        return Err(denied());
    }
    let copies = predecessors::Copies::read(db, store, &decision, &note, epoch)?;
    Ok(Current {
        note,
        decision,
        root_binding: w.root,
        copies,
    })
}

pub(super) fn stage(ctx: &Context<'_>, plan: &Pending, proposal: &str) -> Result<Record> {
    let db = &plan.db;
    if db.conn.is_autocommit() {
        return Err(denied());
    }
    let prior = {
        let store = ctx.owner.store_guard()?;
        read(
            db,
            &store,
            plan.base.decision.id(),
            plan.epoch,
            plan.edition,
        )?
    };
    if prior.decision.binding()? != plan.base.decision.binding()?
        || prior.note.id != plan.base.note.id
        || prior.copies.raw() != plan.base.copies.raw()
        || prior.root_binding != plan.base.root_binding
        || proposal == prior.note.body
        || !source::writable(&prior.note.title, proposal, plan.epoch)
        || (plan.mode == Mode::Undo && prior.copies.previous() != Some(proposal))
        || (plan.mode == Mode::Redo && prior.copies.following() != Some(proposal))
    {
        return Err(denied());
    }
    let before = &prior.note;
    let after = crate::notes::db::save_content(
        &db.conn,
        &before.id,
        &before.title,
        proposal,
        &before.title,
        &before.body,
    )
    .map_err(|_| denied())?;
    let mut expected = before.clone();
    expected.body = proposal.to_owned();
    expected.updated_at = after.updated_at;
    let version = ledger::version(&plan.operation, &after)?;
    if after.updated_at < before.updated_at
        || version != ledger::version(&plan.operation, &expected)?
    {
        return Err(denied());
    }
    let grant = Record {
        operation: plan.operation.clone(),
        created_by: prior.decision.created_by().to_owned(),
        mode: plan.mode,
        prior: prior.decision.id().to_owned(),
        prior_binding: prior.decision.binding()?,
        root_binding: prior.root_binding.clone(),
        old_updated_at: before.updated_at,
        at: now_ms(),
        scope: db.scope.clone(),
        version,
        history: plan.archive()?,
    };
    // The ordinary save must have fired the invalidation trigger. Renew
    // only the exact version matched above in the same IMMEDIATE transaction.
    let first = matches!(&prior.decision, Decision::Original(_));
    let retained = plan.backup()?;
    let backup = retained.as_ref().map(|s| s.as_str());
    if grant.at<prior.decision.at()||db.conn.execute(
        "UPDATE note_owner_copies SET revision_id=?1,revision_binding=?2,revision_open=1,revision_body=?3
         WHERE operation_id=?4 AND note_id=?5 AND binding=?6 AND touched=1
           AND revision_open=0 AND revision_body IS NULL
           AND revision_id IS ?7 AND revision_binding IS ?8
           AND archive_id IS NULL AND archive_binding IS NULL",
        params![grant.operation,grant.binding()?,backup,grant.created_by,before.id,grant.root_binding,
            (!first).then_some(&grant.prior),(!first).then_some(&grant.prior_binding)]
    ).map_err(|_|denied())?!=1{return Err(denied());}
    Ok(grant)
}

pub(super) fn verify(
    plan: &Pending,
    store: &OrchestrationStore,
    grant: &Record,
    text: &str,
) -> Result<()> {
    let current = read(&plan.db, store, &plan.operation, plan.epoch, plan.edition)?;
    if current.decision.binding()? != grant.binding()?
        || current.note.id != plan.base.note.id
        || current.note.title != plan.base.note.title
        || current.note.body != text
        || current.copies.raw() != plan.backup()?.as_ref().map(|s| s.as_str())
        || grant.history != plan.archive()?
    {
        return Err(denied());
    }
    Ok(())
}
