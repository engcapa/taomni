//! Record the upstream's inclusive thinking count and capacity metadata.
//! The prior reasoning column stays exclusive to Responses. Old receipts
//! carry no evidence for these three independent, nullable observations.
use rusqlite::Connection;

const COLUMNS: [(&str, &str); 3] = [
    (
        "claude_thinking",
        "claude_thinking INTEGER CHECK(claude_thinking IS NULL OR (provider='claude-code' AND output_tokens IS NOT NULL AND claude_thinking BETWEEN 0 AND output_tokens))",
    ),
    (
        "claude_service_tier",
        "claude_service_tier INTEGER CHECK(claude_service_tier IS NULL OR (provider='claude-code' AND output_tokens IS NOT NULL AND claude_service_tier IN (1,2,3)))",
    ),
    (
        "claude_speed",
        "claude_speed INTEGER CHECK(claude_speed IS NULL OR (provider='claude-code' AND output_tokens IS NOT NULL AND claude_speed IN (1,2)))",
    ),
];

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    super::messages_cache::extend_responses(conn, 38, &COLUMNS)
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
        db.execute_batch("PRAGMA user_version=37").unwrap();
        db
    }

    fn version(db: &Connection) -> i32 {
        db.pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap()
    }

    fn historical(db: &Connection) {
        let trigger: String = db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name='guard_model_response_usage'",
            [], |r| r.get(0)).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TRIGGER guard_model_response_usage;
             INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                 provider,response_ref,input_tokens,output_tokens,cache_write,claude_writes_5m,claude_writes_1h)
             VALUES('historical','old',1,'g','claude-code',lower(hex(zeroblob(32))),100,10,12,4,8)").unwrap();
        db.execute_batch(&trigger).unwrap();
    }

    #[test]
    fn r1331_historical_messages_do_not_inherit_a_tier_speed_or_thinking_value() {
        let db = old();
        historical(&db);
        initialize_connection(&db).unwrap();
        initialize_connection(&db).unwrap();
        assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
        let retained: bool = db.query_row(
            "SELECT output_tokens=10 AND cache_write=12 AND claude_writes_5m=4 AND claude_writes_1h=8
             AND claude_thinking IS NULL AND claude_service_tier IS NULL AND claude_speed IS NULL
             FROM model_response_usage WHERE operation_id='historical'", [], |r|r.get(0)).unwrap();
        assert!(retained);
        assert!(
            db.execute("UPDATE model_response_usage SET claude_thinking=0", [])
                .is_err()
        );

        // Exercise the independent CHECKs without relying on the pin trigger.
        db.execute_batch("PRAGMA foreign_keys=OFF; DROP TRIGGER guard_model_response_usage")
            .unwrap();
        let sql="INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                 provider,response_ref,input_tokens,output_tokens,claude_thinking,claude_service_tier,claude_speed)
                 VALUES('extra','old',1,'g',?1,lower(hex(randomblob(32))),?2,?2,?3,?4,?5)";
        for (provider, total, thinking, tier, speed) in [
            ("codex", Some(10), 0, 1, 1),
            ("claude-code", None, 0, 1, 2),
            ("claude-code", Some(10), 11, 1, 1),
            ("claude-code", Some(10), -1, 1, 1),
            ("claude-code", Some(10), 3, 4, 2),
            ("claude-code", Some(10), 3, 3, 0),
        ] {
            assert!(
                db.execute(
                    sql,
                    rusqlite::params![provider, total, thinking, tier, speed]
                )
                .is_err()
            );
        }
        assert_eq!(
            db.execute(sql, rusqlite::params!["claude-code", 10, 10, 3, 2])
                .unwrap(),
            1
        );
    }

    #[test]
    fn r1331_profile_upgrade_refuses_preloaded_evidence_fake_columns_and_missing_guards() {
        for change in [
            "ALTER TABLE model_response_usage ADD COLUMN claude_speed INTEGER",
            "DROP TRIGGER seal_model_response_usage",
            "DROP TRIGGER guard_model_response_usage",
            "DROP TRIGGER retain_model_response_usage",
        ] {
            let db = old();
            db.execute_batch(change).unwrap();
            assert!(initialize_connection(&db).is_err());
            assert_eq!(version(&db), 37);
            assert!(
                db.prepare("SELECT claude_thinking FROM model_response_usage")
                    .is_err()
            );
        }
        let db = old();
        historical(&db);
        initialize_connection(&db).unwrap();
        let update: String = db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name='seal_model_response_usage'",
            [], |r| r.get(0)).unwrap();
        db.execute_batch(
            "DROP TRIGGER seal_model_response_usage;
            UPDATE model_response_usage SET claude_service_tier=2; PRAGMA user_version=37",
        )
        .unwrap();
        db.execute_batch(&update).unwrap();
        assert!(initialize_connection(&db).is_err());
        assert_eq!(version(&db), 37);
    }
}
