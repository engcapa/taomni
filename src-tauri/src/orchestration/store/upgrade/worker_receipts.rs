//! Operation identifiers are permanent. SQLite's REPLACE can remove a
//! conflicting row without a DELETE trigger when recursive triggers are off.
//! Check all three identities before INSERT, independent of that setting.
use rusqlite::{Connection, OptionalExtension};

const OPEN: &str = "CREATE TRIGGER begin_worker_session BEFORE INSERT ON worker_session_receipts
WHEN NEW.state IS NOT 'reading'
  OR typeof(NEW.operation_id)!='text' OR length(NEW.operation_id)=0
  OR instr(NEW.operation_id,char(0))!=0
  OR typeof(NEW.generation)!='text' OR length(NEW.generation)=0
  OR instr(NEW.generation,char(0))!=0
  OR typeof(NEW.action)!='text' OR length(NEW.action)=0
  OR instr(NEW.action,char(0))!=0
  OR typeof(NEW.target_digest)!='text' OR length(NEW.target_digest)!=64
  OR length(CAST(NEW.target_digest AS BLOB))!=64 OR NEW.target_digest GLOB '*[^0-9a-f]*'
  OR typeof(NEW.started_at)!='integer' OR typeof(NEW.expires_at)!='integer'
  OR NEW.updated_at IS NOT NEW.started_at OR NEW.expires_at<=NEW.started_at
  OR EXISTS(SELECT 1 FROM worker_session_receipts WHERE operation_id=NEW.operation_id)
  OR EXISTS(SELECT 1 FROM worker_session_receipts WHERE rowid=NEW.rowid)
  OR EXISTS(SELECT 1 FROM worker_session_receipts
      WHERE dispatch_id=NEW.dispatch_id AND state IN ('reading','cancelling','ready'))
  OR NOT EXISTS(
      SELECT 1 FROM dispatches d
      JOIN tasks t ON d.task_id=t.id AND t.active_dispatch_id=d.id AND d.agent_id=t.agent_id
      JOIN runs r ON t.run_id=r.id AND r.state='active'
      JOIN settings p ON p.key='worker.session.plan.v1.'||t.id
        AND json_extract(p.value_json,'$.generation')=NEW.generation
        AND json_extract(p.value_json,'$.run')=t.run_id
        AND json_extract(p.value_json,'$.agent')=t.agent_id
        AND json_extract(p.value_json,'$.action')=NEW.action
      WHERE d.id=NEW.dispatch_id AND d.epoch=NEW.epoch AND t.id=NEW.task_id
        AND t.state='running' AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
        AND t.role='worker' AND t.parent_task_id IS NULL AND json_type(t.spec_json,'$.planOnly')='false'
  )
BEGIN SELECT RAISE(ABORT,'invalid worker session start'); END";

const UPDATE: &str = "CREATE TRIGGER guard_worker_session BEFORE UPDATE ON worker_session_receipts
WHEN NEW.rowid IS NOT OLD.rowid OR NEW.operation_id IS NOT OLD.operation_id
  OR NEW.generation IS NOT OLD.generation OR NEW.task_id IS NOT OLD.task_id
  OR NEW.dispatch_id IS NOT OLD.dispatch_id OR NEW.epoch IS NOT OLD.epoch
  OR NEW.action IS NOT OLD.action OR NEW.target_digest IS NOT OLD.target_digest
  OR NEW.started_at IS NOT OLD.started_at OR NEW.expires_at IS NOT OLD.expires_at
  OR typeof(NEW.updated_at)!='integer' OR NEW.state IS NULL
  OR NOT (
    (OLD.state='reading' AND NEW.state IN ('cancelling','ready','failed','expired','revoked','cancelled','unconfirmed','interrupted'))
    OR (OLD.state='cancelling' AND NEW.state IN ('revoked','cancelled','unconfirmed','interrupted','failed'))
    OR (OLD.state='ready' AND NEW.state IN ('revoked','consumed','expired'))
  )
BEGIN SELECT RAISE(ABORT,'stale worker session'); END";

const RETAIN: &str = "CREATE TRIGGER retain_worker_session BEFORE DELETE ON worker_session_receipts
BEGIN SELECT RAISE(ABORT,'retain worker session'); END";

// SQLite may expose -1 before assigning an implicit rowid. Only after
// assignment can we distinguish that sentinel from an explicit -1.
const ROWID: &str =
    "CREATE TRIGGER check_worker_session_rowid AFTER INSERT ON worker_session_receipts
WHEN NEW.rowid<=0
BEGIN SELECT RAISE(ABORT,'invalid worker session start'); END";

const GUARDS: [(&str, &str); 4] = [
    ("check_worker_session_rowid", ROWID),
    ("begin_worker_session", OPEN),
    ("guard_worker_session", UPDATE),
    ("retain_worker_session", RETAIN),
];

fn verify(conn: &Connection) -> Result<(), String> {
    for (name, expected) in GUARDS {
        let sql: Option<String> = conn
            .query_row(
                "SELECT sql FROM main.sqlite_schema WHERE type='trigger'
                AND tbl_name='worker_session_receipts' AND name=?1",
                [name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("schema v40 worker guard lookup: {e}"))?;
        if sql.as_deref() != Some(expected) {
            return Err("schema v40 missing or incompatible worker receipt guard".into());
        }
    }
    Ok(())
}

pub(super) fn migrate(conn: &Connection, version: i32) -> Result<(), String> {
    if version >= 40 {
        return verify(conn);
    }
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    // Do not rewrite history, reset timestamps or infer approvals. A migration
    // from an older backup must be safe even with live-looking rows.
    tx.execute_batch("DROP TRIGGER IF EXISTS guard_worker_session")
        .map_err(|e| format!("schema v40 old worker guard: {e}"))?;
    for (name, definition) in GUARDS {
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE name=?1)",
                [name],
                |r| r.get(0),
            )
            .map_err(|e| format!("schema v40 worker guard name: {e}"))?;
        if !exists {
            tx.execute_batch(definition)
                .map_err(|e| format!("schema v40 worker guard: {e}"))?;
        }
    }
    verify(&tx)?;
    tx.pragma_update(None, "user_version", 40)
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "worker_receipt_tests.rs"]
mod tests;
