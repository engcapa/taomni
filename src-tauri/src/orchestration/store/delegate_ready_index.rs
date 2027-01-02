//! Additive lookup for durable dispatch facts when a ready roster task has
//! no current or historical dispatch rows. The original event ledger is
//! the authority; this index does not create, migrate or update evidence.
use rusqlite::{Connection, params};

// One expression for both SQL statements is essential: SQLite must be
// able to use the index for the exact predicate, not a lookalike expression.
const TASK_ID: &str = "CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND 65536
    THEN CASE WHEN json_valid(projection_json) THEN json_extract(projection_json,'$.taskId') END END";
const CLAIM_OR_ACTIVE: &str = "event_type IN ('dispatch.claimed','dispatch.active')";
#[cfg(any(target_os = "linux", test))]
const INDEX_NAME: &str = "delegate_ready_dispatch_origin";

#[cfg(any(target_os = "linux", test))]
pub(in crate::orchestration) fn install(db: &Connection) -> rusqlite::Result<()> {
    // CASE short-circuits the extract for malformed or oversized historical
    // rows, including when an old DB first builds the additive index.
    db.execute(
        &format!(
            "CREATE INDEX IF NOT EXISTS {INDEX_NAME}
        ON events(generation,({TASK_ID})) WHERE {CLAIM_OR_ACTIVE}"
        ),
        [],
    )
    .map(drop)
}

fn lookup_sql() -> String {
    format!(
        "SELECT EXISTS(SELECT 1 FROM events WHERE generation=?1
         AND {CLAIM_OR_ACTIVE} AND ({TASK_ID})=?2)"
    )
}

pub(in crate::orchestration) fn has_dispatch_receipt(
    db: &Connection,
    generation: &str,
    task: &str,
) -> rusqlite::Result<bool> {
    db.query_row(&lookup_sql(), params![generation, task], |r| r.get(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2947_ready_dispatch_lookup_index_builds_on_old_rows_and_uses_exact_indexed_predicate() {
        // Build the existing schema without the new index; include malformed
        // and oversized historical rows before installation. No application
        // data or schema version changes are required by this lookup.
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE events(seq INTEGER PRIMARY KEY AUTOINCREMENT,
          generation TEXT NOT NULL,run_id TEXT,entity_id TEXT NOT NULL,revision INTEGER NOT NULL,
          event_type TEXT NOT NULL,projection_json TEXT NOT NULL,created_at INTEGER NOT NULL);
          CREATE INDEX project_billing_origin ON events(entity_id,generation,seq)
             WHERE event_type IN ('run.created','task.created','task.ready','dispatch.claimed');",
        )
        .unwrap();
        {
            let tx = db.transaction().unwrap();
            let mut insert=tx.prepare("INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
                VALUES(?1,'r',?2,1,?3,?4,101)").unwrap();
            for n in 0..20_000 {
                let event = match n % 4 {
                    0 => "dispatch.claimed",
                    1 => "dispatch.active",
                    2 => "task.ready",
                    _ => "other.event",
                };
                insert
                    .execute(params![
                        "gen",
                        format!("d-{n}"),
                        event,
                        serde_json::json!({"taskId":format!("other-{n}")}).to_string()
                    ])
                    .unwrap();
            }
            for (generation, kind, body) in [
                ("gen", "dispatch.active", "{".to_owned()),
                (
                    "gen",
                    "dispatch.claimed",
                    serde_json::json!({"taskId":"target","extra":"x".repeat(70_000)}).to_string(),
                ),
                (
                    "old",
                    "dispatch.claimed",
                    serde_json::json!({"taskId":"target"}).to_string(),
                ),
                (
                    "gen",
                    "task.ready",
                    serde_json::json!({"taskId":"target"}).to_string(),
                ),
            ] {
                insert
                    .execute(params![generation, "unrelated", kind, body])
                    .unwrap();
            }
            drop(insert);
            tx.commit().unwrap();
        }
        let count = |db: &Connection| {
            db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
                .unwrap()
        };
        let before = count(&db);
        assert!(!has_dispatch_receipt(&db, "gen", "target").unwrap());
        install(&db).unwrap();
        install(&db).unwrap();
        assert_eq!(count(&db), before);
        let mut plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {}", lookup_sql()))
            .unwrap();
        let details = plan
            .query_map(params!["gen", "target"], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert!(
            details
                .iter()
                .any(|s| s.contains("SEARCH") && s.contains(INDEX_NAME)),
            "{details:?}"
        );
        drop(plan);
        // New malformed/oversized events also cannot fail normal appends.
        for raw in [
            "{".to_string(),
            serde_json::json!({"taskId":"target","extra":"x".repeat(70_000)}).to_string(),
        ] {
            db.execute("INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
                VALUES('gen','r','unrelated',1,'dispatch.active',?1,102)",[raw]).unwrap();
        }
        assert!(!has_dispatch_receipt(&db, "gen", "target").unwrap());
        assert!(has_dispatch_receipt(&db, "gen", "other-1").unwrap());
        assert!(has_dispatch_receipt(&db, "old", "target").unwrap());
        db.execute("INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
             VALUES('gen','r','d',1,'dispatch.active',?1,103)",[serde_json::json!({"dispatchId":"d","taskId":"target"}).to_string()]).unwrap();
        assert!(has_dispatch_receipt(&db, "gen", "target").unwrap());
        assert_eq!(count(&db), before + 3);
    }
}
