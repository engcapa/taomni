//! A restricted renewal is part of the immutable rollover. Do not store
//! an optional allow-list in a setting that can disappear on restore.
use rusqlite::Connection;

const COLUMN: &str = "restricted_funding_json TEXT CHECK(restricted_funding_json IS NULL OR (scope_key GLOB 'run:*' AND length(restricted_funding_json) BETWEEN 2 AND 8192 AND json_valid(restricted_funding_json)))";

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    super::super::ensure_column(
        &tx,
        "budget_cycle_rollovers",
        "restricted_funding_json",
        "TEXT",
        false,
        None,
        &format!("ALTER TABLE budget_cycle_rollovers ADD COLUMN {COLUMN}"),
    )?;
    // Replayed upgrades must have this exact constraint. No earlier
    // schema could legitimately contain an approved restricted cycle.
    let table: String = tx
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name='budget_cycle_rollovers'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v34 rollover: {e}"))?;
    let clean: bool = tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE restricted_funding_json IS NOT NULL)
        AND (SELECT count(*) FROM sqlite_schema WHERE type='trigger' AND tbl_name='budget_cycle_rollovers'
         AND name IN ('budget_cycle_no_update','budget_cycle_no_delete','budget_cycle_no_replace'))=3",
        [],|r|r.get(0),
    ).map_err(|e|format!("schema v34 renewal: {e}"))?;
    if !clean || !table.contains(COLUMN) {
        return Err("schema v34 incompatible rollover history".into());
    }
    tx.pragma_update(None, "user_version", 34)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::store::schema::{
        ORCHESTRATION_SCHEMA_VERSION, initialize_connection,
    };

    fn prior() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        initialize_connection(&db).unwrap();
        db.execute_batch(
            "ALTER TABLE budget_cycle_rollovers DROP COLUMN restricted_funding_json;
             INSERT INTO budget_cycle_rollovers(scope_key,previous_reset_at_ms,next_reset_at_ms,
              previous_limit_nano,previous_warned_80,closing_settled_nano,closing_late_carry_nano,renewed_at_ms,renewed_by)
              VALUES('run:one',100,250,'125',0,'24','0',150,'desktop-human');
             PRAGMA user_version=33;"
        ).unwrap();
        db
    }

    #[test]
    fn r726_v33_retains_unrestricted_history_and_never_backfills_a_funding_decision() {
        let db = prior();
        for _ in 0..2 {
            initialize_connection(&db).unwrap();
            assert_eq!(
                db.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
                    .unwrap(),
                ORCHESTRATION_SCHEMA_VERSION
            );
            assert!(db.query_row(
                "SELECT count(*)=1 AND min(restricted_funding_json IS NULL AND closing_settled_nano='24')
                 FROM budget_cycle_rollovers",[],|r|r.get::<_,bool>(0)).unwrap());
            assert!(
                db.execute(
                    "UPDATE budget_cycle_rollovers SET restricted_funding_json='{}'",
                    []
                )
                .is_err()
            );
            assert!(
                db.execute("DELETE FROM budget_cycle_rollovers", [])
                    .is_err()
            );
        }
    }

    #[test]
    fn r726_v34_rejects_precreated_columns_and_missing_immutability_guards_atomically() {
        for malformed in [
            "ALTER TABLE budget_cycle_rollovers ADD COLUMN restricted_funding_json INTEGER",
            "ALTER TABLE budget_cycle_rollovers ADD COLUMN restricted_funding_json TEXT",
            "DROP TRIGGER budget_cycle_no_replace",
        ] {
            let db = prior();
            db.execute_batch(malformed).unwrap();
            assert!(initialize_connection(&db).is_err());
            assert_eq!(
                db.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
                    .unwrap(),
                33
            );
            if malformed.starts_with("DROP") {
                assert!(
                    db.prepare("SELECT restricted_funding_json FROM budget_cycle_rollovers")
                        .is_err()
                );
            }
        }
    }
}
