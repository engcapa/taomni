//! Immutable measurements for the single approved DeepSeek turn. Older
//! provider receipts keep their original identifiers and cache semantics.
use rusqlite::Connection;

const TABLE: &str = "CREATE TABLE deepseek_response_usage (
    seq INTEGER PRIMARY KEY,
    operation_id TEXT NOT NULL UNIQUE REFERENCES effects(operation_id),
    dispatch_id TEXT NOT NULL UNIQUE,
    epoch INTEGER NOT NULL CHECK(epoch=1),
    profile_generation TEXT NOT NULL,
    provider TEXT NOT NULL CHECK(provider='deepseek'),
    response_ref TEXT NOT NULL UNIQUE CHECK(length(response_ref)=64 AND response_ref NOT GLOB '*[^0-9a-f]*'),
    input_tokens INTEGER NOT NULL CHECK(input_tokens BETWEEN 1 AND 393216),
    output_tokens INTEGER NOT NULL CHECK(output_tokens BETWEEN 1 AND 8192),
    cache_read INTEGER NOT NULL CHECK(cache_read BETWEEN 0 AND input_tokens),
    FOREIGN KEY(dispatch_id,epoch) REFERENCES dispatch_billing_pins(dispatch_id,epoch)
) STRICT";

const GUARD: &str = "CREATE TRIGGER guard_deepseek_usage BEFORE INSERT ON deepseek_response_usage
WHEN EXISTS(SELECT 1 FROM deepseek_response_usage WHERE operation_id=NEW.operation_id
    OR seq=NEW.seq OR dispatch_id=NEW.dispatch_id OR response_ref=NEW.response_ref)
 OR EXISTS(SELECT 1 FROM all_model_response_usage WHERE dispatch_id=NEW.dispatch_id OR operation_id=NEW.operation_id)
 OR NOT EXISTS(
   SELECT 1 FROM effects e
   JOIN dispatches d ON d.id=e.dispatch_id AND d.task_id=e.task_id AND d.environment_id='local'
   JOIN tasks t ON t.id=e.task_id AND t.run_id=e.run_id AND t.agent_id=d.agent_id
   JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=d.epoch
   JOIN billing_identities b ON b.dispatch_id=d.id AND b.profile_generation=p.profile_generation
        AND b.identity_json=p.identity_json
   JOIN sessions s ON s.id='sess-'||d.id AND s.dispatch_id=d.id AND s.provider=NEW.provider
        AND s.native_session_ref=b.native_session_ref AND s.context_generation=p.epoch
   WHERE e.operation_id=NEW.operation_id AND e.dispatch_id=NEW.dispatch_id
        AND d.agent_id='DeepSeek API' AND d.epoch=NEW.epoch
        AND e.kind='model.request' AND e.state='confirmed'
        AND e.target_ref IN ('deepseek-flash','deepseek-v4-pro')
        AND p.profile_generation=NEW.profile_generation AND p.verified_at_ms BETWEEN 0 AND e.created_at
        AND b.verified_at_ms BETWEEN 0 AND e.created_at AND json_extract(p.identity_json,'$.provider')=NEW.provider)
BEGIN SELECT RAISE(ABORT,'unbound DeepSeek usage'); END";
const SEAL: &str = "CREATE TRIGGER seal_deepseek_usage BEFORE UPDATE ON deepseek_response_usage
BEGIN SELECT RAISE(ABORT,'immutable DeepSeek usage'); END";
const RETAIN: &str = "CREATE TRIGGER retain_deepseek_usage BEFORE DELETE ON deepseek_response_usage
BEGIN SELECT RAISE(ABORT,'retain DeepSeek usage'); END";

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (name, kind, sql) in [
        ("deepseek_response_usage", "TABLE", TABLE),
        ("guard_deepseek_usage", "TRIGGER", GUARD),
        ("seal_deepseek_usage", "TRIGGER", SEAL),
        ("retain_deepseek_usage", "TRIGGER", RETAIN),
    ] {
        let create = sql.replacen(kind, &format!("{kind} IF NOT EXISTS"), 1);
        tx.execute_batch(&create)
            .map_err(|e| format!("schema v41 {name}: {e}"))?;
        let actual: String = tx
            .query_row(
                "SELECT sql FROM sqlite_schema WHERE name=?1",
                [name],
                |row| row.get(0),
            )
            .map_err(|e| format!("schema v41 verify {name}: {e}"))?;
        if actual != sql {
            return Err(format!("schema v41 incompatible {name}"));
        }
    }
    tx.pragma_update(None, "user_version", 41)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::store::schema::{
        ORCHESTRATION_SCHEMA_VERSION, initialize_connection,
    };

    fn version(db: &Connection) -> i32 {
        db.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn r1376_upgrade_keeps_existing_provider_views_and_refuses_unbound_measurements() {
        let db = Connection::open_in_memory().unwrap();
        initialize_connection(&db).unwrap();
        db.execute_batch("DROP TABLE deepseek_response_usage; PRAGMA user_version=40")
            .unwrap();
        initialize_connection(&db).unwrap();
        assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
        assert!(
            db.execute(
                "INSERT INTO deepseek_response_usage VALUES(1,'op','d',1,'p','deepseek',?1,7,11,0)",
                ["a".repeat(64)]
            )
            .is_err()
        );
        db.prepare("SELECT * FROM all_model_response_usage LIMIT 0")
            .unwrap();
        db.prepare("SELECT * FROM deepseek_response_usage LIMIT 0")
            .unwrap();
    }

    #[test]
    fn r1376_cannot_publish_the_usage_table_with_a_substitute_guard() {
        let db = Connection::open_in_memory().unwrap();
        initialize_connection(&db).unwrap();
        db.execute_batch("PRAGMA user_version=40; DROP TRIGGER guard_deepseek_usage;
        CREATE TRIGGER guard_deepseek_usage BEFORE INSERT ON deepseek_response_usage BEGIN SELECT 1; END;").unwrap();
        assert!(initialize_connection(&db).is_err());
        assert_eq!(version(&db), 40);
    }
}
