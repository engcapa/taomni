//! Each upgrade keeps its original transaction, so a failed later step
//! cannot advertise a schema newer than the last successful commit.
#[path = "deepseek_usage.rs"]
mod deepseek_usage;
#[path = "limited_cycle.rs"]
mod limited_cycle;
#[path = "messages_cache.rs"]
mod messages_cache;
#[path = "messages_profile.rs"]
mod messages_profile;
#[path = "response_tier.rs"]
mod response_tier;
#[path = "response_window.rs"]
mod response_window;
#[path = "responses_cache.rs"]
mod responses_cache;
#[path = "usage_cache_basis.rs"]
mod usage_cache_basis;
#[path = "usage_messages.rs"]
mod usage_messages;
#[path = "worker_receipts.rs"]
mod worker_receipts;
use super::model_usage;
use rusqlite::Connection;

pub(super) fn migrate(conn: &Connection, version: i32) -> Result<(), String> {
    if version < 28 {
        crate::orchestration::history_index::migrate(conn)?;
    }
    if version < 29 {
        crate::orchestration::billing_receipts::entitlement::migrate(conn)?;
    }
    if version < 30 {
        crate::orchestration::worker_sessions::workspace::migrate(conn)?;
    }
    if version < 31 {
        model_usage::migrate(conn)?;
    }
    if version < 32 {
        crate::orchestration::worker_sessions::workspace::migrate_projects(conn)?;
    }
    if version < 33 {
        super::model_usage::gemini(conn)?;
    }
    if version < 34 {
        limited_cycle::migrate(conn)?;
    }
    if version < 35 {
        responses_cache::migrate(conn)?;
    }
    if version < 36 {
        messages_cache::migrate(conn)?;
    }
    if version < 37 {
        usage_cache_basis::migrate(conn)?;
    }
    if version < 38 {
        messages_profile::migrate(conn)?;
    }
    if version < 39 {
        usage_messages::migrate(conn)?;
    }
    worker_receipts::migrate(conn, version)?;
    if version < 41 {
        deepseek_usage::migrate(conn)?;
    }
    if version < 42 {
        response_tier::migrate(conn)?;
    }
    if version < 43 {
        response_window::migrate(conn)?;
    }
    Ok(())
}
