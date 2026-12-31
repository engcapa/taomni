//! Responses reports ordinary input, cache hits and writes within the
//! same input count. Preserve the immutable v31 ledger, including unknown
//! totals, with three nullable columns on the very same response row.
use rusqlite::Connection;

const COLUMNS: [(&str, &str); 3] = [
    (
        "codex_writes",
        "codex_writes INTEGER CHECK(codex_writes IS NULL OR (provider='codex' AND input_tokens IS NOT NULL AND codex_writes BETWEEN 0 AND input_tokens-COALESCE(cache_read,0)))",
    ),
    (
        "codex_writes_30m",
        "codex_writes_30m INTEGER CHECK(codex_writes_30m IS NULL OR (codex_writes IS NOT NULL AND codex_writes_30m BETWEEN 0 AND codex_writes))",
    ),
    (
        "codex_writes_12h",
        "codex_writes_12h INTEGER CHECK((codex_writes_12h IS NULL AND codex_writes_30m IS NULL) OR (codex_writes IS NOT NULL AND codex_writes_30m IS NOT NULL AND codex_writes_12h IS NOT NULL AND codex_writes_12h>=0 AND codex_writes_12h=codex_writes-codex_writes_30m))",
    ),
];

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (name, column) in COLUMNS {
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
        .map_err(|e| format!("schema v35 response table: {e}"))?;
    // No historical row could have been issued with these observations.
    // Replaying unrelated earlier migrations may already have the same
    // columns, but never import invented measurements or a weakened guard.
    let fresh:bool=tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM model_response_usage WHERE
           codex_writes IS NOT NULL OR codex_writes_30m IS NOT NULL OR codex_writes_12h IS NOT NULL)",
        [],|r|r.get(0)).map_err(|e|format!("schema v35 response evidence: {e}"))?;
    verify_immutable(&tx, 35)?;
    if !fresh || !COLUMNS.iter().all(|(_, sql)| ddl.contains(sql)) {
        return Err("schema v35 incompatible response cache evidence".into());
    }
    tx.pragma_update(None, "user_version", 35)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn verify_immutable(conn: &Connection, version: i32) -> Result<(), String> {
    // Let SQLite canonicalize the original v31 definitions. A trigger
    // that only has the expected name or error text is insufficient.
    let reference = Connection::open_in_memory().map_err(|e| e.to_string())?;
    super::model_usage::migrate(&reference)?;
    let guard = |db: &Connection, name: &str| {
        db.query_row(
        "SELECT sql FROM sqlite_schema WHERE type='trigger' AND tbl_name='model_response_usage' AND name=?1",
        [name],|r|r.get::<_,String>(0)).map_err(|e|format!("schema v{version} {name}: {e}"))
    };
    for name in [
        "guard_model_response_usage",
        "seal_model_response_usage",
        "retain_model_response_usage",
    ] {
        if guard(conn, name)? != guard(&reference, name)? {
            return Err(format!("schema v{version} incompatible {name}"));
        }
    }
    Ok(())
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
        db.execute_batch("PRAGMA user_version=34").unwrap();
        db
    }

    fn version(db: &Connection) -> i32 {
        db.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn r981_v34_gains_optional_responses_cache_fields_without_backfill_or_relaxing_other_providers()
    {
        let db = old();
        initialize_connection(&db).unwrap();
        initialize_connection(&db).unwrap();
        assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
        let sql: String = db
            .query_row(
                "SELECT sql FROM sqlite_schema WHERE name='model_response_usage'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        for (_, column) in COLUMNS {
            assert_eq!(sql.matches(column).count(), 1);
        }
        assert!(
            db.prepare("SELECT * FROM all_model_response_usage LIMIT 0")
                .is_ok()
        );
        assert!(db.execute("INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,input_tokens,output_tokens,codex_writes)
           VALUES('unbound','d',1,'g','codex',lower(hex(randomblob(32))),80,2,4)",[]).is_err());
        // Isolate the exact column constraints from the independent
        // receipt and FK guards using an empty in-memory projection.
        let definitions = COLUMNS.map(|(_, sql)| sql).join(",");
        db.execute_batch(&format!("CREATE TABLE checks(provider TEXT, input_tokens INTEGER,cache_read INTEGER,{definitions}) STRICT;")).unwrap();
        for row in [
            "'codex',100,30,70,50,20",
            "'codex',0,0,0,0,0",
            "'codex',7,NULL,5,NULL,NULL",
            "'codex',NULL,NULL,NULL,NULL,NULL",
            "'claude-code',50,5,NULL,NULL,NULL",
        ] {
            db.execute(&format!("INSERT INTO checks VALUES({row})"), [])
                .unwrap();
        }
        for row in [
            "'codex',100,30,71,50,21",
            "'codex',100,20,8,4,5",
            "'codex',100,20,8,4,NULL",
            "'codex',100,20,8,NULL,4",
            "'codex',1,0,NULL,0,0",
            "'codex',NULL,NULL,0,NULL,NULL",
            "'codex',10,0,2,3,-1",
            "'codex',100,0,5,-1,6",
            "'claude-code',100,0,0,NULL,NULL",
        ] {
            assert!(
                db.execute(&format!("INSERT INTO checks VALUES({row})"), [])
                    .is_err(),
                "{row}"
            );
        }
    }

    #[test]
    fn r981_upgrade_rejects_precreated_fields_or_lost_immutability_without_a_partial_version() {
        for change in [
            "ALTER TABLE model_response_usage ADD COLUMN codex_writes_30m INTEGER",
            "ALTER TABLE model_response_usage ADD COLUMN codex_writes_12h TEXT",
            "DROP TRIGGER guard_model_response_usage",
            "DROP TRIGGER retain_model_response_usage",
            "DROP TRIGGER seal_model_response_usage",
            "DROP TRIGGER seal_model_response_usage;
             CREATE TRIGGER seal_model_response_usage BEFORE UPDATE ON model_response_usage
             WHEN 0 BEGIN SELECT RAISE(ABORT,'immutable model usage'); END;",
        ] {
            let db = old();
            db.execute_batch(change).unwrap();
            assert!(initialize_connection(&db).is_err(), "{change}");
            assert_eq!(version(&db), 34);
            assert!(
                db.prepare("SELECT codex_writes FROM model_response_usage")
                    .is_err()
            );
        }
    }
}
