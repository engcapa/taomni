use super::*;
use crate::orchestration::store::schema::{ORCHESTRATION_SCHEMA_VERSION, initialize_connection};

fn previous() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    initialize_connection(&db).unwrap();
    db.execute_batch(
        "ALTER TABLE model_response_usage DROP COLUMN codex_pricing_window_id;
        PRAGMA user_version=42;",
    )
    .unwrap();
    db
}

fn version(db: &Connection) -> i32 {
    db.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn insert_only_for_schema_test(db: &Connection, f: impl FnOnce()) {
    // Isolate the column constraints from live effect and account checks.
    let ddl: String = db.query_row(
        "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name='guard_model_response_usage'",
        [], |r| r.get(0)).unwrap();
    db.execute_batch("PRAGMA foreign_keys=OFF; DROP TRIGGER guard_model_response_usage")
        .unwrap();
    f();
    db.execute_batch(&ddl).unwrap();
}

#[test]
fn r1536_existing_service_and_cache_details_never_imply_a_price_pin() {
    let db = previous();
    insert_only_for_schema_test(&db, || {
        db.execute_batch(
            "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,
            profile_generation,provider,response_ref,input_tokens,output_tokens,
            codex_service_tier,codex_writes)
            VALUES('past','d',1,'g','codex',lower(hex(zeroblob(32))),20,4,1,6)",
        )
        .unwrap();
    });
    initialize_connection(&db).unwrap();
    initialize_connection(&db).unwrap();
    assert_eq!(version(&db), ORCHESTRATION_SCHEMA_VERSION);
    let unchanged: bool = db
        .query_row(
            "SELECT codex_pricing_window_id IS NULL AND codex_service_tier=1 AND codex_writes=6
         FROM model_response_usage WHERE operation_id='past'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(unchanged);
    assert!(
        db.execute(
            "UPDATE model_response_usage SET codex_pricing_window_id=1",
            []
        )
        .is_err()
    );
    assert!(db.execute("DELETE FROM model_response_usage", []).is_err());
}

#[test]
fn r1536_new_window_requires_measured_codex_and_a_positive_integer() {
    let db = previous();
    initialize_connection(&db).unwrap();
    insert_only_for_schema_test(&db, || {
        for (provider, counts, window) in [
            ("claude-code", "20,4", "1"),
            ("codex", "NULL,NULL", "1"),
            ("codex", "20,4", "0"),
            ("codex", "20,4", "-1"),
            ("codex", "20,4", "1.2"),
            ("codex", "20,4", "'current'"),
        ] {
            let sql=format!("INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,
                profile_generation,provider,response_ref,input_tokens,output_tokens,codex_pricing_window_id)
                VALUES('new','d',1,'g','{provider}',lower(hex(zeroblob(32))),{counts},{window})");
            assert!(db.execute_batch(&sql).is_err(), "{sql}");
        }
        db.execute_batch("INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,
            profile_generation,provider,response_ref,input_tokens,output_tokens,codex_pricing_window_id)
            VALUES('new','d',1,'g','codex',lower(hex(zeroblob(32))),20,4,1)").unwrap();
    });
    db.execute_batch("PRAGMA user_version=42").unwrap();
    assert!(initialize_connection(&db).is_err());
    assert_eq!(version(&db), 42);
}

#[test]
fn r1536_reject_precreated_columns_and_incomplete_guards_before_version_advance() {
    for ddl in [
        "ALTER TABLE model_response_usage ADD COLUMN codex_pricing_window_id INTEGER",
        "DROP TRIGGER seal_model_response_usage",
        "DROP TRIGGER retain_model_response_usage",
        "DROP TRIGGER guard_model_response_usage",
    ] {
        let db = previous();
        db.execute_batch(ddl).unwrap();
        assert!(initialize_connection(&db).is_err(), "{ddl}");
        assert_eq!(version(&db), 42);
        let exists: bool = db
            .query_row(
                "SELECT count(*) FROM pragma_table_info('model_response_usage')
             WHERE name='codex_pricing_window_id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(exists, ddl.starts_with("ALTER"));
    }
}
