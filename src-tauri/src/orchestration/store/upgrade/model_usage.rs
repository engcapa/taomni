//! Durable provider response counters. They do not create local usage
//! records or release a reservation. Only a signed invoice can do that.
use rusqlite::Connection;

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    // No backfill. A successful effect alone cannot prove a token count.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS model_response_usage (
            seq INTEGER PRIMARY KEY,
            operation_id TEXT NOT NULL UNIQUE REFERENCES effects(operation_id),
            dispatch_id TEXT NOT NULL,
            epoch INTEGER NOT NULL CHECK(epoch>0),
            profile_generation TEXT NOT NULL,
            provider TEXT NOT NULL CHECK(provider IN ('claude-code','codex')),
            response_ref TEXT NOT NULL UNIQUE CHECK(length(response_ref)=64 AND response_ref NOT GLOB '*[^0-9a-f]*'),
            input_tokens INTEGER,
            output_tokens INTEGER,
            cache_read INTEGER,
            cache_write INTEGER,
            reasoning INTEGER,
            CHECK((input_tokens IS NULL AND output_tokens IS NULL AND cache_read IS NULL AND cache_write IS NULL AND reasoning IS NULL)
               OR (input_tokens IS NOT NULL AND input_tokens BETWEEN 0 AND 4294967295
               AND output_tokens IS NOT NULL AND output_tokens BETWEEN 0 AND 65536
               AND (cache_read IS NULL OR cache_read BETWEEN 0 AND input_tokens)
               AND (cache_write IS NULL OR (cache_write BETWEEN 0 AND input_tokens-COALESCE(cache_read,0) AND provider='claude-code'))
               AND (reasoning IS NULL OR (reasoning BETWEEN 0 AND output_tokens AND provider='codex')))),
            FOREIGN KEY(dispatch_id,epoch) REFERENCES dispatch_billing_pins(dispatch_id,epoch)
        ) STRICT;
        CREATE INDEX IF NOT EXISTS model_usage_by_turn ON model_response_usage(dispatch_id,epoch,seq);
        CREATE TRIGGER IF NOT EXISTS guard_model_response_usage BEFORE INSERT ON model_response_usage
        WHEN EXISTS (SELECT 1 FROM model_response_usage WHERE operation_id=NEW.operation_id
                         OR response_ref=NEW.response_ref OR seq=NEW.seq)
         OR NOT EXISTS (
            SELECT 1 FROM effects e
            JOIN dispatches d ON d.id=e.dispatch_id AND d.task_id=e.task_id AND d.environment_id='local'
            JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=NEW.epoch
            WHERE e.operation_id=NEW.operation_id AND e.dispatch_id=NEW.dispatch_id
              AND e.kind='model.request' AND e.state='confirmed'
              AND p.profile_generation=NEW.profile_generation AND p.verified_at_ms BETWEEN 0 AND e.created_at
              AND json_extract(p.identity_json,'$.provider')=NEW.provider)
        BEGIN SELECT RAISE(ABORT,'unbound model usage'); END;
        CREATE TRIGGER IF NOT EXISTS seal_model_response_usage BEFORE UPDATE ON model_response_usage
        BEGIN SELECT RAISE(ABORT,'immutable model usage'); END;
        CREATE TRIGGER IF NOT EXISTS retain_model_response_usage BEFORE DELETE ON model_response_usage
        BEGIN SELECT RAISE(ABORT,'retain model usage'); END;
        PRAGMA user_version=31;"
    ).map_err(|e|format!("schema v31 model usage: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

#[test]
fn r406_v30_keeps_prior_effects_without_inventing_any_model_usage() {
    let db = Connection::open_in_memory().unwrap();
    crate::orchestration::store::schema::initialize_connection(&db).unwrap();
    db.execute_batch(
        "DROP TABLE model_response_usage;
         INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
         VALUES('existing','r','t','d','lookup','model.request','example','confirmed',1,2);
         PRAGMA user_version=30;",
    ).unwrap();
    for _ in 0..2 {
        crate::orchestration::store::schema::initialize_connection(&db).unwrap();
        let rows: (u32,u32) = db.query_row(
            "SELECT (SELECT count(*) FROM effects WHERE state='confirmed'), count(*) FROM model_response_usage",
            [], |r| Ok((r.get(0)?,r.get(1)?))
        ).unwrap();
        assert_eq!(rows, (1, 0));
        assert!(db.execute(
            "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,provider,response_ref)
                VALUES('existing','d',1,'g','codex',?1)",
            ["b".repeat(64)]
        ).is_err());
    }
}

#[test]
fn r406_v31_rolls_back_on_incompatible_tables_and_refuses_a_newer_database() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE model_response_usage(unrelated TEXT); PRAGMA user_version=30;")
        .unwrap();
    assert!(migrate(&db).is_err());
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        30
    );
    db.pragma_update(
        None,
        "user_version",
        super::super::schema::ORCHESTRATION_SCHEMA_VERSION + 1,
    )
    .unwrap();
    assert!(super::super::schema::initialize_connection(&db).is_err());
    assert!(super::super::schema::verify_read_only_schema(&db).is_err());
}
