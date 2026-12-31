//! Capture the signed window seen before dispatch. Older observations
//! cannot prove a price was present at that time, even with an earlier
//! effective date. Their independently linked logs remain usable.
use rusqlite::Connection;

const COLUMN: (&str, &str) = (
    "codex_pricing_window_id",
    "codex_pricing_window_id INTEGER REFERENCES usage_pricing_windows(id)
        CHECK(codex_pricing_window_id IS NULL OR (
            provider='codex' AND input_tokens IS NOT NULL AND output_tokens IS NOT NULL
            AND typeof(codex_pricing_window_id)='integer' AND codex_pricing_window_id>0))",
);

pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    super::messages_cache::extend_responses(conn, 43, &[COLUMN])
}

#[cfg(test)]
#[path = "response_window_tests.rs"]
mod tests;
