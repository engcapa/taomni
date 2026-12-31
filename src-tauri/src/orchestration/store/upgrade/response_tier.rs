//! Only an authenticated Codex completion can supply a service code.
//! Nothing about earlier requests, project settings or scan rows implies one.
use rusqlite::Connection;

const COLUMN: (&str, &str) = (
    "codex_service_tier",
    "codex_service_tier INTEGER CHECK(codex_service_tier IS NULL OR (
        provider='codex' AND input_tokens IS NOT NULL AND output_tokens IS NOT NULL
        AND typeof(codex_service_tier)='integer' AND codex_service_tier BETWEEN 1 AND 7))",
);

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    super::messages_cache::extend_responses(conn, 42, &[COLUMN])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::store::schema::{
        ORCHESTRATION_SCHEMA_VERSION, initialize_connection,
    };

    fn previous() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        initialize_connection(&db).unwrap();
        db.execute_batch(
            "ALTER TABLE model_response_usage DROP COLUMN codex_service_tier;
            PRAGMA user_version=41;",
        )
        .unwrap();
        db
    }

    fn version(db: &Connection) -> i32 {
        db.pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap()
    }

    fn without_insert_guard(db: &Connection, f: impl FnOnce()) {
        let ddl: String = db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name='guard_model_response_usage'",
            [], |r| r.get(0)).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TRIGGER guard_model_response_usage")
            .unwrap();
        f();
        db.execute_batch(&ddl).unwrap();
    }

    #[test]
    fn r1451_upgrading_responses_keeps_old_measurements_without_guessing_a_service() {
        let db = previous();
        without_insert_guard(&db, || {
            db.execute_batch(
                "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,
                profile_generation,provider,response_ref,input_tokens,output_tokens,codex_writes)
                VALUES('past','d',1,'g','codex',lower(hex(zeroblob(32))),20,4,6)",
            )
            .unwrap();
        });
        initialize_connection(&db).unwrap();
        initialize_connection(&db).unwrap();
        assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
        let preserved: bool = db.query_row(
            "SELECT codex_service_tier IS NULL AND input_tokens=20 AND output_tokens=4 AND codex_writes=6
             FROM model_response_usage WHERE operation_id='past'", [], |r| r.get(0)).unwrap();
        assert!(preserved);
        for sql in [
            "UPDATE model_response_usage SET codex_service_tier=1",
            "DELETE FROM model_response_usage",
            "INSERT OR REPLACE INTO model_response_usage SELECT * FROM model_response_usage",
        ] {
            assert!(db.execute_batch(sql).is_err(), "{sql}");
        }
    }

    #[test]
    fn r1451_response_tier_requires_codex_totals_and_a_defined_integer_code() {
        let db = previous();
        initialize_connection(&db).unwrap();
        without_insert_guard(&db, || {
            for (provider, tokens, value) in [
                ("claude-code", "20,4", "1"),
                ("codex", "NULL,NULL", "1"),
                ("codex", "20,4", "0"),
                ("codex", "20,4", "8"),
                ("codex", "20,4", "2.5"),
                ("codex", "20,4", "'priority'"),
            ] {
                let sql=format!("INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,
                    profile_generation,provider,response_ref,input_tokens,output_tokens,codex_service_tier)
                    VALUES('test','d',1,'g','{provider}',lower(hex(zeroblob(32))),{tokens},{value})");
                assert!(db.execute_batch(&sql).is_err(), "{sql}");
            }
            db.execute_batch("INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,
                profile_generation,provider,response_ref,input_tokens,output_tokens,codex_service_tier)
                VALUES('test','d',1,'g','codex',lower(hex(zeroblob(32))),0,0,7)").unwrap();
        });
        db.execute_batch("PRAGMA user_version=41").unwrap();
        assert!(initialize_connection(&db).is_err());
        assert_eq!(version(&db), 41);
    }

    #[test]
    fn r1451_migration_refuses_unconstrained_service_columns_or_lost_immutability() {
        for change in [
            "ALTER TABLE model_response_usage ADD COLUMN codex_service_tier INTEGER",
            "DROP TRIGGER seal_model_response_usage",
            "DROP TRIGGER guard_model_response_usage",
            "DROP TRIGGER retain_model_response_usage",
        ] {
            let db = previous();
            db.execute_batch(change).unwrap();
            assert!(initialize_connection(&db).is_err());
            assert_eq!(version(&db), 41);
            if change.starts_with("DROP") {
                assert!(
                    db.prepare("SELECT codex_service_tier FROM model_response_usage")
                        .is_err()
                );
            }
        }
    }
}
