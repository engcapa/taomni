//! Detect change-and-revert on the existing single writer without invalidating
//! reviews for unrelated event traffic. The connection-local four-row watch
//! contains no permission, query or hits. A new preview replaces it wholesale.
use super::*;

const WATCH: &str = "
CREATE TEMP TABLE IF NOT EXISTS history_group_watch(
    run_id TEXT PRIMARY KEY, index_ref TEXT NOT NULL UNIQUE, ordinal INTEGER NOT NULL UNIQUE,
    review TEXT
);
DELETE FROM temp.history_group_watch;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_run_change
    AFTER UPDATE OF id,project_id,base_ref,coordinator_principal,lead_agent,policy_version,
        state,created_at,settled_at,pinned_repo_root,pinned_base_commit ON main.runs
    BEGIN DELETE FROM history_group_watch WHERE run_id IN (OLD.id,NEW.id); END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_index_change
    AFTER UPDATE ON main.history_indexes
    BEGIN DELETE FROM history_group_watch WHERE index_ref IN (OLD.index_ref,NEW.index_ref); END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_index_remove
    BEFORE DELETE ON main.history_indexes
    BEGIN DELETE FROM history_group_watch WHERE index_ref=OLD.index_ref; END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_index_replace
    AFTER INSERT ON main.history_indexes
    BEGIN DELETE FROM history_group_watch WHERE index_ref=NEW.index_ref; END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_member_change
    AFTER UPDATE ON main.history_documents
    BEGIN DELETE FROM history_group_watch WHERE index_ref IN (OLD.index_ref,NEW.index_ref); END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_member_remove
    BEFORE DELETE ON main.history_documents
    BEGIN DELETE FROM history_group_watch WHERE index_ref=OLD.index_ref; END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_member_replace
    AFTER INSERT ON main.history_documents
    BEGIN DELETE FROM history_group_watch WHERE index_ref=NEW.index_ref; END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_grant_change
    AFTER UPDATE ON main.audit_log
    BEGIN DELETE FROM history_group_watch WHERE index_ref IN (OLD.operation_id,NEW.operation_id)
        OR review IN (OLD.operation_id,NEW.operation_id); END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_grant_remove
    BEFORE DELETE ON main.audit_log
    BEGIN DELETE FROM history_group_watch WHERE index_ref=OLD.operation_id OR review=OLD.operation_id; END;
CREATE TEMP TRIGGER IF NOT EXISTS history_group_grant_replace
    AFTER INSERT ON main.audit_log
    BEGIN DELETE FROM history_group_watch WHERE index_ref=NEW.operation_id OR review=NEW.operation_id; END;
";

pub(super) fn install(s: &OrchestrationStore) -> Result<()> {
    s.conn.execute_batch(WATCH).map_err(|_| unavailable())
}

pub(super) fn add(s: &OrchestrationStore, ordinal: i64, run: &str, id: &str) -> Result<()> {
    s.conn
        .execute(
            "INSERT INTO temp.history_group_watch(run_id,index_ref,ordinal) VALUES (?1,?2,?3)",
            params![run, id, ordinal],
        )
        .map_err(|_| unavailable())?;
    Ok(())
}

pub(super) fn require(s: &OrchestrationStore, ordinal: i64, run: &str, id: &str) -> Result<()> {
    if !s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM temp.history_group_watch WHERE run_id=?1 AND index_ref=?2 AND ordinal=?3)",
        params![run,id,ordinal],|r|r.get::<_,bool>(0)
    ).map_err(|_|unavailable())? {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn bind(s: &OrchestrationStore, review: &str, count: usize) -> Result<()> {
    let updated = s
        .conn
        .execute(
            "UPDATE temp.history_group_watch SET review=?1 WHERE review IS NULL",
            [review],
        )
        .map_err(|_| unavailable())?;
    if updated != count {
        return Err(changed());
    }
    Ok(())
}
