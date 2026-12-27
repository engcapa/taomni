use rusqlite::{Connection, OptionalExtension, params};

pub(super) fn migrate_v8(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS p3_ssh_unsettled_lookup ON p3_ssh_executions(task_id)
         WHERE liveness != 'exited_reclaimed';
         CREATE TRIGGER IF NOT EXISTS guard_ssh_start BEFORE INSERT ON p3_ssh_executions
         WHEN NEW.liveness != 'exited_reclaimed' AND EXISTS (
             SELECT 1 FROM p3_ssh_executions WHERE task_id=NEW.task_id AND liveness!='exited_reclaimed'
         ) BEGIN SELECT RAISE(ABORT,'unsettled SSH execution'); END;
         CREATE TABLE IF NOT EXISTS delegated_tasks(
             task_id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
             grant_id TEXT NOT NULL REFERENCES grants(id)
         );
         CREATE VIEW IF NOT EXISTS delegation_ceiling AS
           SELECT dt.task_id, g.id AS grant_id,g.expires_at
           FROM delegated_tasks dt JOIN tasks t ON t.id=dt.task_id
           JOIN grants g ON g.id=dt.grant_id AND g.run_id=t.run_id
           WHERE g.revoked_at IS NULL
             AND EXISTS(SELECT 1 FROM json_each(g.actions_json) WHERE value='delegate.task')
             AND EXISTS(SELECT 1 FROM json_each(g.labels_json) WHERE value='internal')
             AND EXISTS(SELECT 1 FROM json_each(g.destinations_json) WHERE value='local:workspace')
             AND NOT EXISTS(SELECT value FROM json_each(t.requested_scope_json)
                            EXCEPT SELECT value FROM json_each(g.actions_json));
         CREATE TABLE IF NOT EXISTS revision_origins(
             task_id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
             origin_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE
         );
         UPDATE approvals SET canonical_args_json=NULL;
         UPDATE external_mcp_write_ops SET content_text='' WHERE state='applied'
            OR approval_id IN (SELECT id FROM approvals WHERE state NOT IN ('allowed','open'));
         CREATE TRIGGER IF NOT EXISTS redact_closed_writes AFTER UPDATE OF state,consumed_at ON approvals
         WHEN NEW.state NOT IN ('allowed','open') OR NEW.consumed_at IS NOT NULL
         BEGIN UPDATE external_mcp_write_ops SET content_text='' WHERE approval_id=NEW.id; END;
         CREATE TRIGGER IF NOT EXISTS redact_revoked_writes AFTER UPDATE OF revoked_at_ms ON p3_external_mcp_grants
         WHEN NEW.revoked_at_ms IS NOT NULL
         BEGIN UPDATE external_mcp_write_ops SET content_text='' WHERE grant_id=NEW.grant_id; END;
         PRAGMA user_version=8;"
    ).map_err(|e| format!("schema v8: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn migrate_v9(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS pr_poll_state(
           pr_key TEXT PRIMARY KEY REFERENCES pr_watches(pr_key) ON DELETE CASCADE,
           due_ms INTEGER NOT NULL,
           checks_hash TEXT, conflict INTEGER, queued INTEGER
         );
         UPDATE automation_triggers SET enabled=0,config_json=json_remove(config_json,'$.secret')
           WHERE kind='webhook' AND json_valid(config_json) AND json_type(config_json,'$.secret') IS NOT NULL;
         PRAGMA user_version=9;",
    )
    .map_err(|e| format!("schema v9: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn migrate_v10(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS mobile_handovers(
        id TEXT PRIMARY KEY,run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
        generation TEXT NOT NULL,device TEXT NOT NULL,target TEXT NOT NULL,
        state TEXT NOT NULL,expires INTEGER NOT NULL,created INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS mobile_handovers_run ON mobile_handovers(run_id,created);
    CREATE TABLE IF NOT EXISTS pr_delivery(
        id TEXT PRIMARY KEY, generation TEXT NOT NULL, actor TEXT NOT NULL,
        binding TEXT NOT NULL, phase TEXT NOT NULL, result TEXT, expires INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS pr_revision_queue(
        pr_key TEXT PRIMARY KEY REFERENCES pr_watches(pr_key) ON DELETE CASCADE,
        head TEXT NOT NULL, wake_seq INTEGER NOT NULL, plan TEXT
    );
    PRAGMA user_version=10;",
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn migrate_v11(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "ALTER TABLE mobile_handovers ADD COLUMN direction TEXT NOT NULL DEFAULT 'desktop'
           CHECK(direction IN ('desktop','mobile'));
         CREATE INDEX mobile_handovers_device ON mobile_handovers(device,state,generation);
         PRAGMA user_version=11;",
    )
    .map_err(|e| format!("schema v11: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
#[test]
fn v11_preserves_existing_phone_to_desktop_receipts() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE mobile_handovers(id TEXT,device TEXT,state TEXT,generation TEXT);
        INSERT INTO mobile_handovers VALUES('h','p','pending','g'); PRAGMA user_version=10;",
    )
    .unwrap();
    migrate_v11(&conn).unwrap();
    let direction: String = conn
        .query_row(
            "SELECT direction FROM mobile_handovers WHERE id='h'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(direction, "desktop");
    assert!(
        conn.execute("UPDATE mobile_handovers SET direction='invalid'", [])
            .is_err()
    );
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        11
    );
}

pub(super) fn migrate_v12(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    // Pre-upgrade pending offers cannot prove continuity of device authority.
    tx.execute_batch(
        "ALTER TABLE mobile_handovers ADD COLUMN device_epoch INTEGER NOT NULL DEFAULT 0;
         UPDATE mobile_handovers SET state='revoked' WHERE state='pending';
         PRAGMA user_version=12;",
    )
    .map_err(|e| format!("schema v12: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

#[test]
fn v12_only_revokes_legacy_pending_handovers() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE mobile_handovers(id TEXT,state TEXT);
        INSERT INTO mobile_handovers VALUES('offer','pending'),('done','accepted'),('declined','rejected');
        PRAGMA user_version=11;").unwrap();
    migrate_v12(&db).unwrap();
    let states: Vec<(String, i64)> = db
        .prepare("SELECT state,device_epoch FROM mobile_handovers ORDER BY rowid")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        states,
        vec![
            ("revoked".into(), 0),
            ("accepted".into(), 0),
            ("rejected".into(), 0)
        ]
    );
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        12
    );
}

/// The v13 additions may already be present in a compatible database whose
/// earlier schema marker was restored. Never drop data or invent a digest,
/// and reject an existing column with a different type or constraint.
fn ensure_v13_column(
    conn: &Connection,
    table: &str,
    column: &str,
    kind: &str,
    not_null: bool,
    default: Option<&str>,
    sql: &str,
) -> Result<(), String> {
    let existing: Option<(String, bool, Option<String>)> = conn
        .query_row(
            "SELECT type, `notnull`, dflt_value FROM pragma_table_info(?1) WHERE name=?2",
            params![table, column],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| format!("inspect schema v13 {table}.{column}: {e}"))?;
    match existing {
        Some((actual, required, initial))
            if actual.eq_ignore_ascii_case(kind)
                && required == not_null
                && initial.as_deref() == default =>
        {
            Ok(())
        }
        Some(_) => Err(format!("incompatible schema v13 column {table}.{column}")),
        None => conn
            .execute_batch(sql)
            .map_err(|e| format!("add schema v13 {table}.{column}: {e}")),
    }
}

pub(super) fn migrate_v13(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (table, column, kind, not_null, default, sql) in [
        (
            "webhook_deliveries",
            "payload_sha256",
            "TEXT",
            false,
            None,
            "ALTER TABLE webhook_deliveries ADD COLUMN payload_sha256 TEXT;",
        ),
        (
            "webhook_deliveries",
            "state",
            "TEXT",
            true,
            Some("'fired'"),
            "ALTER TABLE webhook_deliveries ADD COLUMN state TEXT NOT NULL DEFAULT 'fired';",
        ),
        (
            "automation_triggers",
            "blocked_slot_sec",
            "INTEGER",
            false,
            None,
            "ALTER TABLE automation_triggers ADD COLUMN blocked_slot_sec INTEGER;",
        ),
        (
            "automation_triggers",
            "blocked_reason",
            "TEXT",
            false,
            None,
            "ALTER TABLE automation_triggers ADD COLUMN blocked_reason TEXT;",
        ),
    ] {
        ensure_v13_column(&tx, table, column, kind, not_null, default, sql)?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_webhook_trigger_received ON webhook_deliveries(trigger_id,received_at_ms);
         UPDATE webhook_deliveries SET state='expired' WHERE state IN ('blocked_credentials','blocked_budget') AND payload_sha256 IS NULL;
         PRAGMA user_version=13;"
    ).map_err(|e|format!("schema v13: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

#[test]
fn v13_keeps_legacy_deliveries_terminal_without_fabricating_digests() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE webhook_deliveries(delivery_id TEXT PRIMARY KEY,trigger_id TEXT,received_at_ms INTEGER);
        INSERT INTO webhook_deliveries VALUES('past','trig',100);
        CREATE TABLE automation_triggers(id TEXT PRIMARY KEY);
        PRAGMA user_version=12;").unwrap();
    migrate_v13(&db).unwrap();
    let row: (Option<String>, String) = db
        .query_row(
            "SELECT payload_sha256,state FROM webhook_deliveries WHERE delivery_id='past'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, (None, "fired".into()));
    // An earlier schema marker may have been restored along with compatible
    // existing columns; data and terminal receipts must remain unchanged.
    db.execute_batch("PRAGMA user_version=12; INSERT INTO webhook_deliveries(delivery_id,trigger_id,received_at_ms,state) VALUES('unbound','trig',101,'blocked_budget');").unwrap();
    migrate_v13(&db).unwrap();
    let rows = db
        .prepare("SELECT state,payload_sha256 FROM webhook_deliveries ORDER BY received_at_ms")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(rows, vec![("fired".into(), None), ("expired".into(), None)]);
}

/// Explicitly closed budget periods are immutable; live reservations retain
/// their original reset identity and can still receive legitimate late usage.
pub(super) fn migrate_v14(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS budget_cycle_rollovers (
        scope_key TEXT NOT NULL, previous_reset_at_ms INTEGER NOT NULL, next_reset_at_ms INTEGER NOT NULL,
        previous_limit_nano TEXT NOT NULL, previous_warned_80 INTEGER NOT NULL CHECK(previous_warned_80 IN (0,1)),
        closing_settled_nano TEXT NOT NULL, closing_late_carry_nano TEXT NOT NULL,
        renewed_at_ms INTEGER NOT NULL, renewed_by TEXT NOT NULL,
        PRIMARY KEY(scope_key,previous_reset_at_ms), UNIQUE(scope_key,next_reset_at_ms),
        CHECK(previous_reset_at_ms<=renewed_at_ms AND renewed_at_ms<next_reset_at_ms)
    );
    CREATE TRIGGER IF NOT EXISTS budget_cycle_no_update BEFORE UPDATE ON budget_cycle_rollovers
        BEGIN SELECT RAISE(ABORT,'immutable budget period'); END;
    CREATE TRIGGER IF NOT EXISTS budget_cycle_no_delete BEFORE DELETE ON budget_cycle_rollovers
        BEGIN SELECT RAISE(ABORT,'immutable budget period'); END;
    CREATE TABLE IF NOT EXISTS budget_cycle_baselines (
        scope_key TEXT NOT NULL, dispatch_id TEXT NOT NULL, turn_id TEXT NOT NULL,
        next_reset_at_ms INTEGER NOT NULL, accounted_nano TEXT NOT NULL,
        PRIMARY KEY(scope_key,dispatch_id,turn_id),
        FOREIGN KEY(scope_key,next_reset_at_ms) REFERENCES budget_cycle_rollovers(scope_key,next_reset_at_ms),
        FOREIGN KEY(scope_key,dispatch_id,turn_id) REFERENCES budget_reservations(scope_key,dispatch_id,turn_id)
    );
    PRAGMA user_version=14;").map_err(|e|format!("schema v14: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}
