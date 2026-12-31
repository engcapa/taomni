//! Dedicated, additive SQLite format. Never interpret a mailbox or a view
//! as this database. No SQL shared with CalDAV, drafts or delivery queues.
use super::{Action, Event, Outcome, RpcError, unavailable};
use rusqlite::{Connection, OptionalExtension, params};
use taomni_mail_api::local_calendar::{MAX_ENTRIES, valid_account};

use taomni_mail_api::local_calendar::APPLICATION_ID;
const TABLE: &str = "CREATE TABLE device_calendar(
    account TEXT NOT NULL,
    id TEXT NOT NULL,
    title TEXT NOT NULL,
    starts INTEGER NOT NULL,
    ends INTEGER NOT NULL,
    offset_minutes INTEGER NOT NULL,
    PRIMARY KEY(account,id)
) STRICT, WITHOUT ROWID";

type Result<T> = std::result::Result<T, RpcError>;

pub(super) fn schema(db: &Connection, initialize: bool) -> Result<()> {
    let app: i32 = db
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .map_err(|_| unavailable())?;
    let version: i32 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|_| unavailable())?;
    let count: i64 = db
        .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
        .map_err(|_| unavailable())?;
    if initialize && app == 0 && version == 0 && count == 0 {
        db.execute_batch(TABLE).map_err(|_| unavailable())?;
        db.pragma_update(None, "application_id", APPLICATION_ID)
            .map_err(|_| unavailable())?;
        db.pragma_update(None, "user_version", 1)
            .map_err(|_| unavailable())?;
        return schema(db, false);
    }
    if app != APPLICATION_ID || version != 1 || count != 1 {
        return Err(unavailable());
    }
    let declared: String = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='device_calendar' AND type='table'",
            [],
            |r| r.get(0),
        )
        .map_err(|_| unavailable())?;
    if declared != TABLE {
        return Err(unavailable());
    }
    Ok(())
}

fn event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
    Ok(Event {
        id: row.get(0)?,
        title: row.get(1)?,
        start_ms: row.get(2)?,
        end_ms: row.get(3)?,
        offset_minutes: row.get(4)?,
    })
}

fn slot(db: &Connection, account: &str, id: &str) -> Result<Option<Event>> {
    let result=db.query_row(
        "SELECT id,title,starts,ends,offset_minutes FROM device_calendar WHERE account=?1 AND id=?2",
        [account,id],event).optional().map_err(|_|unavailable())?;
    if result.as_ref().is_some_and(|v| !v.valid() || v.id != id) {
        return Err(unavailable());
    }
    Ok(result)
}

fn page(db: &Connection, account: &str) -> Result<Vec<Event>> {
    let mut stmt = db
        .prepare(
            "SELECT id,title,starts,ends,offset_minutes FROM device_calendar
         WHERE account=?1 ORDER BY starts,id LIMIT ?2",
        )
        .map_err(|_| unavailable())?;
    let entries = stmt
        .query_map(params![account, MAX_ENTRIES as i64 + 1], event)
        .map_err(|_| unavailable())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| unavailable())?;
    if entries.len() > MAX_ENTRIES || entries.iter().any(|v| !v.valid()) {
        return Err(unavailable());
    }
    Ok(entries)
}

// Mutations are executed under Store's immediate transaction. The host
// compares the exact original event again before deleting a single row.
pub(super) fn execute(
    db: &Connection,
    account: &str,
    action: &Action,
    now: i64,
) -> Result<Outcome> {
    if !valid_account(account) || !action.allowed(now) || (action.writes() && db.is_autocommit()) {
        return Err(unavailable());
    }
    match action {
        Action::Availability { window } => Ok(Outcome::Availability {
            summary: super::availability::read(db, account, *window, now)?,
        }),
        Action::List {} => Ok(Outcome::Entries {
            events: page(db, account)?,
        }),
        Action::Get { id } => Ok(match slot(db, account, id)? {
            Some(event) => Outcome::Found { event },
            None => Outcome::Missing {},
        }),
        Action::Create { event } => {
            let current = page(db, account)?;
            if current.len() >= MAX_ENTRIES
                || current.iter().any(|v| {
                    v.id == event.id
                        || (v.start_ms == event.start_ms
                            && v.end_ms == event.end_ms
                            && v.title == event.title)
                })
            {
                return Err(unavailable());
            }
            let inserted=db.execute(
                "INSERT INTO device_calendar(account,id,title,starts,ends,offset_minutes) VALUES(?1,?2,?3,?4,?5,?6)",
                params![account,event.id,event.title,event.start_ms,event.end_ms,event.offset_minutes]
            ).map_err(|_|unavailable())?;
            if inserted != 1 || slot(db, account, &event.id)?.as_ref() != Some(event) {
                return Err(unavailable());
            }
            Ok(Outcome::Created {
                event: event.clone(),
            })
        }
        Action::Remove { event } => {
            let removed = db
                .execute(
                    "DELETE FROM device_calendar WHERE account=?1 AND id=?2 AND title=?3
                 AND starts=?4 AND ends=?5 AND offset_minutes=?6",
                    params![
                        account,
                        event.id,
                        event.title,
                        event.start_ms,
                        event.end_ms,
                        event.offset_minutes
                    ],
                )
                .map_err(|_| unavailable())?;
            if removed != 1 || slot(db, account, &event.id)?.is_some() {
                return Err(unavailable());
            }
            Ok(Outcome::Removed {
                id: event.id.clone(),
            })
        }
    }
}
