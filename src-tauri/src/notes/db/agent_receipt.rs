//! Only the original, unchanged owner-created note may be archived by
//! its receipt. Observe writes from every connection, including old clients
//! and same-second edits that restore the original text (ABA).
use rusqlite::{Connection, Result};

pub(super) fn init(db: &Connection) -> Result<()> {
    // Never recreate a missing witness around old records. The independent
    // write path checks the entire installed schema before use. Ordinary
    // Notes must remain usable if only this extension cannot be trusted.
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='note_owner_copies'
          OR name GLOB 'note_owner_watch_*')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    // SQLite includes DDL in the savepoint. Never leave a partially
    // installed set of guards on upgrade, also inside a caller transaction.
    db.execute_batch("SAVEPOINT note_owner_upgrade")?;
    if let Err(error) = install(db) {
        db.execute_batch("ROLLBACK TO note_owner_upgrade; RELEASE note_owner_upgrade")?;
        return Err(error);
    }
    db.execute_batch("RELEASE note_owner_upgrade")
}

fn install(db: &Connection) -> Result<()> {
    // No text or credentials. Removal of the note in the ordinary editor
    // must leave an invalidated receipt to prevent adoption by the same id.
    db.execute_batch(
        "CREATE TABLE note_owner_copies(
            operation_id TEXT PRIMARY KEY NOT NULL,
            note_id TEXT NOT NULL UNIQUE,
            tag_id TEXT NOT NULL,
            binding TEXT NOT NULL,
            touched INTEGER NOT NULL DEFAULT 0 CHECK (touched IN (0,1)),
            archive_id TEXT UNIQUE,
            archive_binding TEXT,
            CHECK ((archive_id IS NULL) = (archive_binding IS NULL)),
            CHECK (archive_id IS NULL OR touched=1)
        );
        CREATE INDEX note_owner_by_tag ON note_owner_copies(tag_id) WHERE touched=0;",
    )?;
    // Fixed compile-time relation names only. Inserts matter for REPLACE,
    // where the implicit deletion need not invoke the delete trigger.
    for (table, column, owner) in [
        ("notes", "id", "note_id"),
        ("note_tags", "id", "tag_id"),
        ("note_tag_links", "note_id", "note_id"),
        ("note_steps", "note_id", "note_id"),
        ("note_alert_events", "note_id", "note_id"),
    ] {
        for (event, previous, current) in [
            ("insert", false, true),
            ("update", true, true),
            ("delete", true, false),
        ] {
            let mut keys = Vec::new();
            if previous {
                keys.push(format!("OLD.{column}"));
            }
            if current {
                keys.push(format!("NEW.{column}"));
            }
            let keys = keys.join(",");
            db.execute_batch(&format!(
                "CREATE TRIGGER note_owner_watch_{table}_{event} AFTER {event} ON {table}
                 BEGIN
                    UPDATE note_owner_copies SET touched=1
                     WHERE touched=0 AND {owner} IN ({keys});
                 END;"
            ))?;
        }
    }
    Ok(())
}
