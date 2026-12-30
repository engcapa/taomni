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

// Keep v31 intact, including all immutable receipts and their sequence
// numbers. The provider pinned to a dispatch cannot change mid-turn.
pub(super) fn gemini(conn: &Connection) -> Result<(), String> {
    const TABLE:&str="CREATE TABLE gemini_response_usage (
        seq INTEGER PRIMARY KEY,
        operation_id TEXT NOT NULL UNIQUE REFERENCES effects(operation_id),
        dispatch_id TEXT NOT NULL UNIQUE,
        epoch INTEGER NOT NULL CHECK(epoch=1),
        profile_generation TEXT NOT NULL,
        provider TEXT NOT NULL CHECK(provider='google-gemini'),
        response_ref TEXT NOT NULL UNIQUE CHECK(length(response_ref)=64 AND response_ref NOT GLOB '*[^0-9a-f]*'),
        input_tokens INTEGER NOT NULL CHECK(input_tokens BETWEEN 1 AND 4294967295),
        output_tokens INTEGER NOT NULL CHECK(output_tokens BETWEEN 1 AND 8192 AND input_tokens+output_tokens<=4294967295),
        cache_read INTEGER CHECK(cache_read IS NULL OR cache_read BETWEEN 0 AND input_tokens),
        cache_write INTEGER CHECK(cache_write IS NULL),
        reasoning INTEGER CHECK(reasoning IS NULL OR reasoning BETWEEN 0 AND output_tokens-1),
        FOREIGN KEY(dispatch_id,epoch) REFERENCES dispatch_billing_pins(dispatch_id,epoch)
    ) STRICT";
    const GUARD:&str="CREATE TRIGGER guard_gemini_usage BEFORE INSERT ON gemini_response_usage
    WHEN EXISTS (SELECT 1 FROM gemini_response_usage WHERE operation_id=NEW.operation_id
                     OR response_ref=NEW.response_ref OR seq=NEW.seq OR dispatch_id=NEW.dispatch_id)
      OR EXISTS (SELECT 1 FROM model_response_usage WHERE dispatch_id=NEW.dispatch_id OR operation_id=NEW.operation_id)
      OR NOT EXISTS (
        SELECT 1 FROM effects e
        JOIN dispatches d ON d.id=e.dispatch_id AND d.task_id=e.task_id AND d.environment_id='local'
        JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=NEW.epoch
        JOIN billing_identities b ON b.dispatch_id=d.id AND b.profile_generation=p.profile_generation
            AND b.identity_json=p.identity_json
        JOIN sessions s ON s.id='sess-'||d.id AND s.dispatch_id=d.id AND s.provider=NEW.provider
            AND s.native_session_ref=b.native_session_ref AND s.context_generation=p.epoch
        WHERE e.operation_id=NEW.operation_id AND e.dispatch_id=NEW.dispatch_id
          AND e.kind='model.request' AND e.state='confirmed' AND d.agent_id='ACP · Gemini'
          AND p.profile_generation=NEW.profile_generation AND p.verified_at_ms BETWEEN 0 AND e.created_at
          AND b.verified_at_ms BETWEEN 0 AND e.created_at AND json_extract(p.identity_json,'$.provider')=NEW.provider)
    BEGIN SELECT RAISE(ABORT,'unbound Gemini usage'); END";
    const SEAL: &str = "CREATE TRIGGER seal_gemini_usage BEFORE UPDATE ON gemini_response_usage
    BEGIN SELECT RAISE(ABORT,'immutable Gemini usage'); END";
    const RETAIN: &str = "CREATE TRIGGER retain_gemini_usage BEFORE DELETE ON gemini_response_usage
    BEGIN SELECT RAISE(ABORT,'retain Gemini usage'); END";
    const VIEW:&str="CREATE VIEW all_model_response_usage AS
        SELECT seq,operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
               input_tokens,output_tokens,cache_read,cache_write,reasoning FROM model_response_usage
        UNION ALL
        SELECT seq,operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
               input_tokens,output_tokens,cache_read,cache_write,reasoning FROM gemini_response_usage";

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (name, kind, sql) in [
        ("gemini_response_usage", "TABLE", TABLE),
        ("guard_gemini_usage", "TRIGGER", GUARD),
        ("seal_gemini_usage", "TRIGGER", SEAL),
        ("retain_gemini_usage", "TRIGGER", RETAIN),
        ("all_model_response_usage", "VIEW", VIEW),
    ] {
        let statement = sql.replacen(kind, &format!("{kind} IF NOT EXISTS"), 1);
        tx.execute_batch(&statement)
            .map_err(|e| format!("schema v33 {name}: {e}"))?;
        // A partial restore must not replace the guards with an unrelated
        // table, empty trigger or view with a matching name.
        let stored: String = tx
            .query_row("SELECT sql FROM sqlite_schema WHERE name=?1", [name], |r| {
                r.get(0)
            })
            .map_err(|e| format!("schema v33 verify {name}: {e}"))?;
        if stored != sql {
            return Err(format!("schema v33 incompatible {name}"));
        }
    }
    tx.prepare("SELECT * FROM all_model_response_usage LIMIT 0")
        .map_err(|e| format!("schema v33 evidence: {e}"))?;
    tx.pragma_update(None, "user_version", 33)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[test]
fn r601_usage_upgrade_preserves_the_original_ledger_and_refuses_impostor_objects() {
    let db = Connection::open_in_memory().unwrap();
    let init = super::super::schema::initialize_connection;
    init(&db).unwrap();
    let original: String = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='model_response_usage'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    db.execute_batch(
        "DROP VIEW all_model_response_usage; DROP TABLE gemini_response_usage;
        CREATE TABLE gemini_response_usage(unrelated TEXT);
        PRAGMA user_version=32;",
    )
    .unwrap();
    assert!(init(&db).is_err());
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        32
    );
    db.execute_batch(
        "DROP TABLE gemini_response_usage;
        CREATE VIEW all_model_response_usage AS SELECT 1;",
    )
    .unwrap();
    assert!(init(&db).is_err());
    assert!(db.prepare("SELECT * FROM gemini_response_usage").is_err());
    db.execute_batch("DROP VIEW all_model_response_usage")
        .unwrap();
    for _ in 0..2 {
        init(&db).unwrap();
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            i64::from(super::super::schema::ORCHESTRATION_SCHEMA_VERSION)
        );
        assert_eq!(
            db.query_row(
                "SELECT sql FROM sqlite_schema WHERE name='model_response_usage'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            original
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM all_model_response_usage", [], |r| r
                .get::<_, u32>(
                0
            ))
            .unwrap(),
            0
        );
        assert!(db.execute("INSERT INTO gemini_response_usage(operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,input_tokens,output_tokens)
            VALUES('op','d',1,'g','google-gemini',?1,4,5)", ["e".repeat(64)]).is_err());
    }
}
