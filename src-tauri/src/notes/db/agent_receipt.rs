//! Only the original untouched version may be archived. The revision
//! receipt can keep one prior body or a bounded sequence, with each
//! boundary verified by the original owner's separate local decisions.
//! Every ordinary write, even an ABA through an old client, retires both
//! kinds of authority and discards the entire sequence.
use rusqlite::{Connection, Result};

fn inventory(db: &Connection) -> Result<Vec<(String, String)>> {
    db.prepare(
        "SELECT name,sql FROM sqlite_schema
         WHERE name='note_owner_copies' OR name='note_owner_by_tag'
            OR name GLOB 'note_owner_watch_*'
         ORDER BY name LIMIT 18",
    )?
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

pub(super) fn init(db: &Connection) -> Result<()> {
    // Do not repair a missing witness around an existing receipt. Only
    // upgrade the exact old schema, with all fifteen original triggers.
    db.execute_batch("SAVEPOINT note_owner_upgrade")?;
    if let Err(error) = install(db) {
        db.execute_batch("ROLLBACK TO note_owner_upgrade; RELEASE note_owner_upgrade")?;
        return Err(error);
    }
    db.execute_batch("RELEASE note_owner_upgrade")
}

fn install(db: &Connection) -> Result<()> {
    let current = inventory(db)?;
    if current.is_empty() {
        create_v1(db)?;
    } else {
        if current.len() != 17 || current.iter().any(|(_, sql)| sql.contains("revision_open")) {
            return Ok(());
        }
        // SQLite stores normalized DDL. Build the known v1 definitions
        // independently so a partial or edited set is never upgraded.
        let template = Connection::open_in_memory()?;
        template.execute_batch(
            "CREATE TABLE notes(id);CREATE TABLE note_tags(id);
            CREATE TABLE note_tag_links(note_id);CREATE TABLE note_steps(note_id);
            CREATE TABLE note_alert_events(note_id);",
        )?;
        create_v1(&template)?;
        let names = watch(&template, false)?;
        if inventory(&template)? != current {
            return Ok(());
        }
        for name in names {
            db.execute_batch(&format!("DROP TRIGGER {name}"))?;
        }
    }
    // Existing touched receipts stay retired. Nothing gains a revision by
    // upgrade. No earlier body survives an ordinary edit.
    db.execute_batch(
        "ALTER TABLE note_owner_copies ADD COLUMN revision_id TEXT;
         ALTER TABLE note_owner_copies ADD COLUMN revision_binding TEXT;
         ALTER TABLE note_owner_copies ADD COLUMN revision_open INTEGER NOT NULL DEFAULT 0 CHECK(revision_open IN (0,1));
         ALTER TABLE note_owner_copies ADD COLUMN revision_body TEXT
          CHECK(revision_body IS NULL OR (revision_open=1 AND touched=1 AND revision_id IS NOT NULL
             AND revision_binding IS NOT NULL AND archive_id IS NULL
             AND length(CAST(revision_body AS BLOB)) BETWEEN 1 AND 16384));
         CREATE INDEX note_owner_current_by_tag ON note_owner_copies(tag_id) WHERE revision_open=1;
         CREATE UNIQUE INDEX note_owner_revision ON note_owner_copies(revision_id) WHERE revision_id IS NOT NULL;"
    )?;
    watch(db, true)?;
    Ok(())
}

fn create_v1(db: &Connection) -> Result<()> {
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
    Ok(())
}

fn watch(db: &Connection, versions: bool) -> Result<Vec<String>> {
    let mut names = Vec::new();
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
            names.push(format!("note_owner_watch_{table}_{event}"));
            let operation = if versions {
                // Ordinary writes permanently invalidate both the original
                // archive grant and the latest version. This includes all
                // old clients and same-second content ABA.
                format!(
                    "UPDATE note_owner_copies SET touched=1,revision_open=0,revision_body=NULL
                     WHERE (touched=0 OR revision_open=1) AND {owner} IN ({keys});"
                )
            } else {
                format!(
                    "UPDATE note_owner_copies SET touched=1
                     WHERE touched=0 AND {owner} IN ({keys});"
                )
            };
            db.execute_batch(&format!(
                "CREATE TRIGGER note_owner_watch_{table}_{event} AFTER {event} ON {table}
                 BEGIN
                    {operation}
                 END;"
            ))?;
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn legacy() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE notes(id);CREATE TABLE note_tags(id);
            CREATE TABLE note_tag_links(note_id);CREATE TABLE note_steps(note_id);
            CREATE TABLE note_alert_events(note_id);",
        )
        .unwrap();
        create_v1(&db).unwrap();
        watch(&db, false).unwrap();
        db.execute_batch(
            "INSERT INTO note_owner_copies(operation_id,note_id,tag_id,binding,touched)
             VALUES('old','n','t','proof',0),('retired','r','t','proof',1);",
        )
        .unwrap();
        db
    }

    #[test]
    fn r661_exact_v1_upgrade_is_repeatable_and_preserves_both_untouched_and_retired_receipts() {
        let db = legacy();
        db.execute_batch("BEGIN").unwrap();
        init(&db).unwrap();
        db.execute_batch("ROLLBACK").unwrap();
        assert!(
            db.prepare("SELECT revision_id FROM note_owner_copies")
                .is_err()
        );
        for _ in 0..2 {
            init(&db).unwrap();
            assert_eq!(inventory(&db).unwrap().len(), 17);
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM note_owner_copies
                WHERE touched=(operation_id='retired') AND revision_id IS NULL
                  AND revision_binding IS NULL AND revision_open=0 AND revision_body IS NULL",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                2
            );
        }
        let template = Connection::open_in_memory().unwrap();
        crate::notes::db::init_db(&template).unwrap();
        assert_eq!(inventory(&db).unwrap(), inventory(&template).unwrap());
        db.execute_batch("INSERT INTO notes VALUES('n')").unwrap();
        assert_eq!(
            db.query_row("SELECT SUM(touched) FROM note_owner_copies", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }

    #[test]
    fn r661_damaged_legacy_guards_never_rearm_old_notes_and_leave_the_ordinary_editor_available() {
        for damage in [
            "DROP TRIGGER note_owner_watch_notes_update",
            "DROP TRIGGER note_owner_watch_note_tag_links_delete",
            "DROP INDEX note_owner_by_tag",
            "ALTER TABLE note_owner_copies ADD COLUMN unknown_flag INTEGER",
        ] {
            let db = legacy();
            db.execute_batch(damage).unwrap();
            let original = inventory(&db).unwrap();
            init(&db).unwrap();
            assert_eq!(inventory(&db).unwrap(), original);
            assert!(
                db.prepare("SELECT revision_id FROM note_owner_copies")
                    .is_err()
            );
            db.execute_batch("INSERT INTO notes VALUES('ordinary')")
                .unwrap();
        }
    }
}
