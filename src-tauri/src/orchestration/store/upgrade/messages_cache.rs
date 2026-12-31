//! A historical total does not establish how long any write was stored.
//! Add both optional lifetimes on the original immutable Messages response.
use rusqlite::Connection;

const COLUMNS: [(&str, &str); 2] = [
    (
        "claude_writes_5m",
        "claude_writes_5m INTEGER CHECK(claude_writes_5m IS NULL OR (provider='claude-code' AND cache_write IS NOT NULL AND claude_writes_5m BETWEEN 0 AND cache_write))",
    ),
    (
        "claude_writes_1h",
        "claude_writes_1h INTEGER CHECK((claude_writes_1h IS NULL AND claude_writes_5m IS NULL) OR (provider='claude-code' AND cache_write IS NOT NULL AND claude_writes_5m IS NOT NULL AND claude_writes_1h IS NOT NULL AND claude_writes_1h>=0 AND claude_writes_1h=cache_write-claude_writes_5m))",
    ),
];

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    extend_responses(conn, 36, &COLUMNS)
}

/// The only callers supply static Messages measurement columns. Every
/// schema version must commit independently with the original guards.
pub(super) fn extend_responses(
    conn: &Connection,
    version: i32,
    columns: &[(&'static str, &'static str)],
) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    super::responses_cache::verify_immutable(&tx, version)?;
    for &(name, column) in columns {
        super::super::ensure_column(
            &tx,
            "model_response_usage",
            name,
            "INTEGER",
            false,
            None,
            &format!("ALTER TABLE model_response_usage ADD COLUMN {column}"),
        )?;
    }
    let ddl: String = tx
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name='model_response_usage'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v{version} response table: {e}"))?;
    // Replaying a schema upgrade over a later, empty fixture must be
    // idempotent. An earlier database cannot contain these observations.
    let populated = columns
        .iter()
        .map(|(name, _)| format!("{name} IS NOT NULL"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let prefilled: bool = tx
        .query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM model_response_usage WHERE {populated})"),
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v{version} response evidence: {e}"))?;
    if prefilled || !columns.iter().all(|(_, sql)| ddl.contains(sql)) {
        return Err(format!("schema v{version} incompatible Messages evidence"));
    }
    tx.pragma_update(None, "user_version", version)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::store::schema::{
        ORCHESTRATION_SCHEMA_VERSION, initialize_connection,
    };

    fn old() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        initialize_connection(&db).unwrap();
        for (name, _) in COLUMNS.into_iter().rev() {
            db.execute_batch(&format!(
                "ALTER TABLE model_response_usage DROP COLUMN {name}"
            ))
            .unwrap();
        }
        db.execute_batch("PRAGMA user_version=35").unwrap();
        db
    }

    fn version(db: &Connection) -> i32 {
        db.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn r1221_messages_upgrade_preserves_a_total_only_row_and_rejects_cross_provider_splits() {
        let db = old();
        let guard:String=db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name='guard_model_response_usage'",
            [], |r| r.get(0)).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TRIGGER guard_model_response_usage;")
            .unwrap();
        let insert="INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                         provider,response_ref,input_tokens,output_tokens,cache_read,cache_write)
                    VALUES('historical','old',1,'g','claude-code',lower(hex(zeroblob(32))),100,10,8,12)";
        db.execute_batch(insert).unwrap();
        db.execute_batch(&guard).unwrap();
        initialize_connection(&db).unwrap();
        initialize_connection(&db).unwrap();
        assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
        let old: (i64, Option<i64>, Option<i64>) = db
            .query_row(
                "SELECT cache_write,claude_writes_5m,claude_writes_1h FROM model_response_usage",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(old, (12, None, None));
        assert!(
            db.execute(
                "UPDATE model_response_usage SET claude_writes_5m=11,claude_writes_1h=1",
                []
            )
            .is_err()
        );
        // Exercise CHECK constraints independently of the pin trigger.
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TRIGGER guard_model_response_usage;")
            .unwrap();
        let sql="INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                         provider,response_ref,input_tokens,output_tokens,cache_read,cache_write,
                         claude_writes_5m,claude_writes_1h)
                    VALUES('candidate','one',1,'g',?1,lower(hex(randomblob(32))),100,10,8,?2,?3,?4)";
        for values in [
            ("claude-code", Some(12), None, Some(12)),
            ("claude-code", Some(12), Some(12), None),
            ("claude-code", Some(12), Some(13), Some(-1)),
            ("claude-code", Some(12), Some(-1), Some(13)),
            ("claude-code", Some(12), Some(0), Some(11)),
            ("claude-code", None, Some(0), Some(0)),
            ("codex", None, Some(0), Some(0)),
        ] {
            assert!(db.execute(sql, values).is_err());
        }
        assert_eq!(db.execute(sql, ("claude-code", 12, 12, 0)).unwrap(), 1);
    }

    #[test]
    fn r1221_messages_upgrade_does_not_adopt_forged_columns_or_partial_trigger_guards() {
        for change in [
            "ALTER TABLE model_response_usage ADD COLUMN claude_writes_1h TEXT",
            "ALTER TABLE model_response_usage ADD COLUMN claude_writes_5m INTEGER",
            "DROP TRIGGER seal_model_response_usage",
            "DROP TRIGGER guard_model_response_usage",
            "DROP TRIGGER retain_model_response_usage;
             CREATE TRIGGER retain_model_response_usage BEFORE DELETE ON model_response_usage
             WHEN 0 BEGIN SELECT RAISE(ABORT,'retain model usage'); END;",
        ] {
            let db = old();
            db.execute_batch(change).unwrap();
            assert!(initialize_connection(&db).is_err(), "{change}");
            assert_eq!(version(&db), 35);
            assert!(
                db.prepare("SELECT claude_writes_5m,claude_writes_1h FROM model_response_usage")
                    .is_err()
            );
        }
    }
}
