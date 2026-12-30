//! Only the staging database receives these changes. A portable backup
//! keeps current Notes contents but no owner-only previous body or active
//! revision. This is also required on hosts without the owner UI.
use super::SnapshotContext;
use rusqlite::{Connection, OpenFlags, config::DbConfig};
use std::path::Path;

const ERROR: &str = "Cannot verify the private Notes backup copy";

pub(super) fn scrub(path: &Path, context: &SnapshotContext) -> Result<(), String> {
    context.check()?;
    let info = path.symlink_metadata().map_err(|_| ERROR)?;
    crate::plugin::data_contract::require_file(&info).map_err(|_| ERROR)?;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| ERROR)?;
    context.sqlite(&db, || {
        if remove_predecessors(&db).unwrap_or(false) {
            Ok(())
        } else {
            Err(ERROR.into())
        }
    })
}

fn remove_predecessors(db: &Connection) -> rusqlite::Result<bool> {
    for (setting, expected) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
    ] {
        if db.set_db_config(setting, expected)? != expected {
            return Ok(false);
        }
    }
    let table: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE name='note_owner_copies')",
        [],
        |r| r.get(0),
    )?;
    if !table {
        return Ok(true);
    }
    let columns = db
        .prepare("PRAGMA main.table_xinfo(note_owner_copies)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let original = [
        "operation_id",
        "note_id",
        "tag_id",
        "binding",
        "touched",
        "archive_id",
        "archive_binding",
    ];
    if columns == original {
        return Ok(true);
    }
    if columns.len() != 11
        || columns[..7] != original
        || columns[7..]
            != [
                "revision_id",
                "revision_binding",
                "revision_open",
                "revision_body",
            ]
    {
        return Ok(false);
    }
    let mode: String = db.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
    let secure: i64 = db.query_row("PRAGMA secure_delete=ON", [], |r| r.get(0))?;
    if mode != "delete" || secure != 1 {
        return Ok(false);
    }
    let changed = db.execute(
        "UPDATE note_owner_copies SET revision_open=0,revision_body=NULL,revision_id=NULL,revision_binding=NULL
         WHERE revision_open<>0 OR revision_body IS NOT NULL OR revision_id IS NOT NULL OR revision_binding IS NOT NULL",
        [],
    )?;
    if changed > 0 {
        db.execute_batch("VACUUM")?;
    }
    db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM note_owner_copies
        WHERE revision_open IS NOT 0 OR revision_body IS NOT NULL OR revision_id IS NOT NULL OR revision_binding IS NOT NULL)",
        [],
        |r| r.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::db;

    #[test]
    fn r661_notes_backup_omits_predecessors_and_never_rearms_an_archive() {
        let db = Connection::open_in_memory().unwrap();
        db::init_db(&db).unwrap();
        db.execute_batch(
            "INSERT INTO note_owner_copies(operation_id,note_id,tag_id,binding)
             VALUES('untouched','a','tag','original');
             INSERT INTO note_owner_copies(operation_id,note_id,tag_id,binding,touched,
                 revision_id,revision_binding,revision_open,revision_body)
             VALUES('owned','b','tag','created',1,'update','paired',1,'previous');",
        )
        .unwrap();
        // An in-memory database cannot claim the required DELETE journal.
        assert!(!remove_predecessors(&db).unwrap());
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("stage.db");
        let context = SnapshotContext::default();
        crate::backup::snapshot_context::hot_backup_conn(&db, &path, &context).unwrap();
        scrub(&path, &context).unwrap();
        let copy = Connection::open(&path).unwrap();
        assert_eq!(copy.query_row(
            "SELECT COUNT(*) FROM note_owner_copies WHERE revision_open=0 AND revision_body IS NULL AND revision_id IS NULL AND revision_binding IS NULL
             AND touched=(operation_id='owned')",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        assert_eq!(
            db.query_row(
                "SELECT revision_body FROM note_owner_copies WHERE note_id='b'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "previous"
        );
        assert!(
            !std::fs::read(path)
                .unwrap()
                .windows(8)
                .any(|s| s == b"previous")
        );
    }

    #[test]
    fn r661_backup_legacy_and_unknown_receipt_shapes_never_guess_hidden_columns() {
        let db = Connection::open_in_memory().unwrap();
        assert!(remove_predecessors(&db).unwrap());
        db.execute_batch("CREATE TABLE note_owner_copies(operation_id,note_id,tag_id,binding,touched,archive_id,archive_binding);").unwrap();
        assert!(remove_predecessors(&db).unwrap());
        db.execute_batch("ALTER TABLE note_owner_copies ADD COLUMN revision_body TEXT")
            .unwrap();
        assert!(!remove_predecessors(&db).unwrap());
    }

    #[test]
    fn r836_notes_backup_scrubs_all_visible_and_expired_slots_without_reactivating_the_original_note()
     {
        use crate::notes::db::CreateNoteInput;
        let source = Connection::open_in_memory().unwrap();
        db::init_db(&source).unwrap();
        let note = db::create_note(
            &source,
            &CreateNoteInput {
                title: Some("Workshop summary".into()),
                body: Some("Current public paragraphs".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let hidden = [
            "Private local slot four",
            "Private local slot three",
            "Private local slot two",
            "Private local slot one",
        ];
        let all = hidden.join("");
        source
            .execute(
                "INSERT INTO note_owner_copies(operation_id,note_id,tag_id,binding,touched,
                 revision_id,revision_binding,revision_open,revision_body)
             VALUES('creation',?1,'tag','original',1,'current','paired',1,?2)",
                rusqlite::params![note.id, all],
            )
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("portable.db");
        let context = SnapshotContext::default();
        crate::backup::snapshot_context::hot_backup_conn(&source, &path, &context).unwrap();
        scrub(&path, &context).unwrap();
        scrub(&path, &context).unwrap();
        let copy = Connection::open(&path).unwrap();
        assert_eq!(
            db::get_note(&copy, &note.id).unwrap().unwrap().body,
            note.body
        );
        assert!(copy.query_row("SELECT touched=1 AND revision_open=0 AND revision_body IS NULL
             AND revision_id IS NULL AND revision_binding IS NULL FROM note_owner_copies WHERE operation_id='creation'",
             [],|r|r.get::<_,bool>(0)).unwrap());
        drop(copy);
        let raw = std::fs::read(&path).unwrap();
        for private in hidden {
            assert!(!raw.windows(private.len()).any(|s| s == private.as_bytes()));
        }
        assert_eq!(
            source
                .query_row("SELECT revision_body FROM note_owner_copies", [], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap(),
            all
        );
    }

    #[test]
    fn r876_notes_backup_drops_redo_only_and_mixed_receipts_even_after_notes_initialization() {
        let source = Connection::open_in_memory().unwrap();
        db::init_db(&source).unwrap();
        let hidden = [
            "Forward edition only",
            "Earlier local text",
            "Later local text",
        ];
        for (i, raw) in [hidden[0].to_owned(), hidden[1..].join("")]
            .iter()
            .enumerate()
        {
            let operation = format!("created-{i}");
            let revision = format!("approved-{i}");
            let note = db::create_note(
                &source,
                &db::CreateNoteInput {
                    title: Some(format!("Workshop {i}")),
                    body: Some("Current public text".into()),
                    ..Default::default()
                },
            )
            .unwrap();
            source.execute("INSERT INTO note_owner_copies(operation_id,note_id,tag_id,binding,touched,revision_id,revision_binding,revision_open,revision_body)
          VALUES(?1,?2,'tag','original',1,?3,'paired',1,?4)",rusqlite::params![operation,note.id,revision,raw]).unwrap();
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("portable.db");
        let context = SnapshotContext::default();
        crate::backup::snapshot_context::hot_backup_conn(&source, &path, &context).unwrap();
        scrub(&path, &context).unwrap();
        let raw = std::fs::read(&path).unwrap();
        for text in hidden {
            assert!(!raw.windows(text.len()).any(|w| w == text.as_bytes()));
        }
        let copy = Connection::open(&path).unwrap();
        for _ in 0..2 {
            db::init_db(&copy).unwrap();
        }
        let count = copy
            .query_row(
                "SELECT COUNT(*) FROM note_owner_copies c JOIN notes n ON n.id=c.note_id
         WHERE touched=1 AND revision_open=0 AND revision_body IS NULL AND revision_id IS NULL
         AND revision_binding IS NULL AND n.body='Current public text'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(source.query_row("SELECT count(*) FROM note_owner_copies WHERE revision_open=1 AND revision_body IS NOT NULL",[],|r|r.get::<_,i64>(0)).unwrap(),2);
    }
}
