//! Old rows can include aggregate writes stored as five-minute writes.
//! Keep their original counters, price and window, without assigning a TTL.
use rusqlite::Connection;

const COLUMN: &str = "cache_write_basis TEXT NOT NULL DEFAULT 'legacy'
         CHECK(cache_write_basis IN ('legacy','total','reported','conflict')
           AND (cache_write_basis NOT IN ('total','conflict') OR cache_write_1h_tokens=0)
           AND (cache_write_basis!='conflict' OR cache_write_5m_tokens>0))";

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    super::super::ensure_column(
        &tx,
        "usage_records",
        "cache_write_basis",
        "TEXT",
        true,
        Some("'legacy'"),
        &format!("ALTER TABLE usage_records ADD COLUMN {COLUMN}"),
    )?;
    let ddl: String = tx
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name='usage_records'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v37 usage table: {e}"))?;
    let prefilled: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM usage_records WHERE cache_write_basis!='legacy')",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v37 unsupported prior evidence: {e}"))?;
    if prefilled || !ddl.contains(COLUMN) {
        return Err("schema v37 incompatible usage cache evidence".into());
    }
    tx.pragma_update(None, "user_version", 37)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}
