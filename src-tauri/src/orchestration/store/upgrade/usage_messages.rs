//! Preserve the reporting scope of Claude transcript measurements.
//! Unknown and contradictory evidence must never be inferred from a
//! historical zero. Independent gateway reports stay in their own table.
use rusqlite::Connection;

const COLUMNS: [(&str,&str);3]=[
    ("messages_tier","messages_tier INTEGER CHECK(messages_tier IS NULL OR (
     source_kind='claude_jsonl' AND provider_instance='claude-code' AND typeof(messages_tier)='integer' AND messages_tier IN (-1,1,2,3)))"),
    ("messages_speed","messages_speed INTEGER CHECK(messages_speed IS NULL OR (
     source_kind='claude_jsonl' AND provider_instance='claude-code' AND typeof(messages_speed)='integer' AND messages_speed IN (-1,1,2)))"),
    ("messages_thinking_at","messages_thinking_at INTEGER CHECK(messages_thinking_at IS NULL OR (
     source_kind='claude_jsonl' AND provider_instance='claude-code' AND typeof(messages_thinking_at)='integer'
     AND reasoning_tokens BETWEEN 0 AND output_tokens
     AND (messages_thinking_at=-1 OR messages_thinking_at BETWEEN reasoning_tokens AND output_tokens)))"),
];

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (name, definition) in COLUMNS {
        super::super::ensure_column(
            &tx,
            "usage_records",
            name,
            "INTEGER",
            false,
            None,
            &format!("ALTER TABLE usage_records ADD COLUMN {definition}"),
        )?;
    }
    let sql: String = tx
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='usage_records' AND type='table'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v39 usage table: {e}"))?;
    let prefilled: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM usage_records WHERE messages_tier IS NOT NULL
        OR messages_speed IS NOT NULL OR messages_thinking_at IS NOT NULL)",
            [],
            |r| r.get(0),
        )
        .map_err(|e| format!("schema v39 earlier response metadata: {e}"))?;
    if prefilled
        || !COLUMNS
            .iter()
            .all(|(_, definition)| sql.contains(definition))
    {
        return Err("schema v39 unsupported transcript columns".into());
    }
    tx.pragma_update(None, "user_version", 39)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}
