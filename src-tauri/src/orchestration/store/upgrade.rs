#[cfg(test)]
mod fenced_exit_tests;
mod model_usage;
mod recent;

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

/// Additive columns may already be present in a compatible database whose
/// earlier schema marker was restored. Never drop data or invent a digest,
/// and reject an existing column with a different type or constraint.
fn ensure_column(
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
        .map_err(|e| format!("inspect schema {table}.{column}: {e}"))?;
    match existing {
        Some((actual, required, initial))
            if actual.eq_ignore_ascii_case(kind)
                && required == not_null
                && initial.as_deref() == default =>
        {
            Ok(())
        }
        Some(_) => Err(format!("incompatible schema column {table}.{column}")),
        None => conn
            .execute_batch(sql)
            .map_err(|e| format!("add schema {table}.{column}: {e}")),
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
        ensure_column(&tx, table, column, kind, not_null, default, sql)?;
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

/// Persist fire-time financing independently of mutable task parameters and
/// retain a separate receipt for verified process-tree exit after fencing.
pub(super) fn migrate_v15(conn: &Connection) -> Result<(), String> {
    // Check each original actor.stop() event before MAX. A malformed later
    // observation must neither release a slot nor displace a real receipt.
    const EXIT_EVENTS: &str = "SELECT d.id AS dispatch_id,MAX(e.created_at) AS confirmed_at_ms
        FROM dispatches d JOIN events e ON e.entity_id=d.id
        WHERE d.state='fenced' AND d.slot_held IN (0,1)
          AND typeof(d.created_at)='integer' AND typeof(d.fenced_at)='integer'
          AND typeof(e.created_at)='integer' AND d.created_at<=d.fenced_at AND d.fenced_at<=e.created_at
          AND e.event_type IN ('dispatch.provider_binding_stopped','dispatch.disconnected_unverifiable')
          AND json_valid(e.projection_json)
          AND json_extract(e.projection_json,'$.dispatchId')=d.id
          AND json_type(e.projection_json,'$.confirmedExited')='true' GROUP BY d.id";
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(&format!("CREATE TABLE IF NOT EXISTS automation_run_budgets (
        run_id TEXT PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
        trigger_id TEXT NOT NULL,
        scope_key TEXT NOT NULL,
        estimated_nano TEXT,
        turn_mode TEXT
    );
    CREATE TABLE IF NOT EXISTS fenced_dispatch_exits (
        dispatch_id TEXT PRIMARY KEY REFERENCES dispatches(id) ON DELETE CASCADE,
        confirmed_at_ms INTEGER NOT NULL, pid INTEGER
    );
    INSERT OR IGNORE INTO automation_run_budgets(run_id,trigger_id,scope_key,estimated_nano,turn_mode)
        SELECT t.run_id,json_extract(t.spec_json,'$.triggerId'),
               COALESCE(json_extract(t.spec_json,'$.budgetScopeKey'),'trigger:'||json_extract(t.spec_json,'$.triggerId')),
               json_extract(t.spec_json,'$.estimatedTurnNano'),json_extract(t.spec_json,'$.turnMode')
        FROM tasks t WHERE t.parent_task_id IS NULL AND json_valid(t.spec_json)
          AND json_extract(t.spec_json,'$.kind') IN ('cron','webhook')
          AND json_type(t.spec_json,'$.triggerId')='text';
    INSERT OR IGNORE INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms) {EXIT_EVENTS};
    -- A conflicting receipt survives INSERT OR IGNORE. Reclaim only if the
    -- recorded observation is the same one selected from the original events.
    UPDATE dispatches SET slot_held=0 WHERE state='fenced' AND slot_held=1 AND id IN (
        SELECT p.dispatch_id FROM ({EXIT_EVENTS}) p JOIN fenced_dispatch_exits f
          ON f.dispatch_id=p.dispatch_id AND typeof(f.confirmed_at_ms)='integer'
          AND f.confirmed_at_ms=p.confirmed_at_ms);
    PRAGMA user_version=15;")).map_err(|e|format!("schema v15: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

/// A price version fixes its rates, while each successful observation has its
/// own immutable validity window. Legacy history can only retain the window
/// still present in the old database; never fabricate a missing prior window.
pub(super) fn migrate_v16(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS usage_pricing_windows (
            id INTEGER PRIMARY KEY,
            pricing_version TEXT NOT NULL REFERENCES usage_pricing_table(pricing_version),
            fetched_at_ms INTEGER NOT NULL,
            stale_after_ms INTEGER NOT NULL,
            UNIQUE(pricing_version,fetched_at_ms)
         );
         CREATE TABLE IF NOT EXISTS usage_pricing_current (
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            window_id INTEGER NOT NULL REFERENCES usage_pricing_windows(id)
         );
         INSERT INTO usage_pricing_windows(pricing_version,fetched_at_ms,stale_after_ms)
           SELECT pricing_version,fetched_at_ms,stale_after_ms FROM usage_pricing_table
           WHERE 1 ON CONFLICT(pricing_version,fetched_at_ms) DO NOTHING;
         INSERT INTO usage_pricing_current(singleton,window_id)
           SELECT 1,id FROM usage_pricing_windows ORDER BY fetched_at_ms DESC,pricing_version DESC LIMIT 1
           ON CONFLICT(singleton) DO NOTHING;
         CREATE TRIGGER IF NOT EXISTS usage_pricing_version_no_update BEFORE UPDATE ON usage_pricing_table
            BEGIN SELECT RAISE(ABORT,'immutable pricing version'); END;
         CREATE TRIGGER IF NOT EXISTS usage_pricing_version_no_delete BEFORE DELETE ON usage_pricing_table
            BEGIN SELECT RAISE(ABORT,'immutable pricing version'); END;
         CREATE TRIGGER IF NOT EXISTS usage_pricing_window_no_update BEFORE UPDATE ON usage_pricing_windows
            BEGIN SELECT RAISE(ABORT,'immutable pricing window'); END;
         CREATE TRIGGER IF NOT EXISTS usage_pricing_window_no_delete BEFORE DELETE ON usage_pricing_windows
            BEGIN SELECT RAISE(ABORT,'immutable pricing window'); END;",
    ).map_err(|e| format!("schema v16: {e}"))?;
    ensure_column(
        &tx,
        "usage_records",
        "pricing_window_id",
        "INTEGER",
        false,
        None,
        "ALTER TABLE usage_records ADD COLUMN pricing_window_id INTEGER REFERENCES usage_pricing_windows(id);",
    )?;
    tx.execute_batch("PRAGMA user_version=16;")
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[test]
fn v16_preserves_legacy_pricing_window_and_rejects_history_rewrites() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE usage_pricing_table(
        pricing_version TEXT PRIMARY KEY,fetched_at_ms INTEGER,stale_after_ms INTEGER,rates_json TEXT);
        CREATE TABLE usage_records(record_key TEXT PRIMARY KEY,pricing_version TEXT);
        INSERT INTO usage_pricing_table VALUES('legacy',100,200,'[]');
        INSERT INTO usage_records VALUES('row','legacy'); PRAGMA user_version=15;").unwrap();
    migrate_v16(&db).unwrap();
    let row: (String, i64, i64) = db
        .query_row(
            "SELECT w.pricing_version,w.fetched_at_ms,w.stale_after_ms
         FROM usage_pricing_current c JOIN usage_pricing_windows w ON w.id=c.window_id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(row, ("legacy".into(), 100, 200));
    assert!(
        db.execute("UPDATE usage_pricing_table SET fetched_at_ms=300", [])
            .is_err()
    );
    assert!(
        db.execute("UPDATE usage_pricing_windows SET fetched_at_ms=300", [])
            .is_err()
    );
    let legacy: Option<i64> = db
        .query_row(
            "SELECT pricing_window_id FROM usage_records WHERE record_key='row'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(legacy, None);
    // A compatible database with an older marker still cannot rewrite history.
    migrate_v16(&db).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM usage_pricing_windows", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

/// An observed token delta, request-level invoice line and process exit are
/// not a verified final cost for a fenced turn. No legacy proof is fabricated.
pub(super) fn migrate_v17(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS fenced_turn_final_costs (
            dispatch_id TEXT NOT NULL REFERENCES dispatches(id) ON DELETE CASCADE,
            reservation_turn_id TEXT NOT NULL,
            provider_instance TEXT NOT NULL,
            native_session_ref TEXT NOT NULL,
            native_turn_id TEXT NOT NULL,
            receipt_id TEXT NOT NULL,
            revision INTEGER NOT NULL CHECK(revision>0),
            amount_nano TEXT NOT NULL,
            confirmed_at_ms INTEGER NOT NULL,
            PRIMARY KEY(dispatch_id,reservation_turn_id),
            UNIQUE(provider_instance,receipt_id),
            UNIQUE(provider_instance,native_session_ref,native_turn_id)
         );
         PRAGMA user_version=17;",
    )
    .map_err(|e| format!("schema v17: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

/// Keep the schema dispatcher bounded as new migrations are added.
pub(super) fn migrate_recent(conn: &Connection, version: i32) -> Result<(), String> {
    if version < 16 {
        migrate_v16(conn)?;
    }
    if version < 17 {
        migrate_v17(conn)?;
    }
    if version < 18 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS signed_price_receipts(
                pricing_version TEXT PRIMARY KEY REFERENCES usage_pricing_table(pricing_version),
                issuer TEXT NOT NULL, sequence INTEGER NOT NULL CHECK(sequence>0),
                envelope TEXT NOT NULL, UNIQUE(issuer,sequence)
             );
             CREATE TRIGGER IF NOT EXISTS immutable_signed_price_receipts
             BEFORE UPDATE ON signed_price_receipts BEGIN
                SELECT RAISE(ABORT,'immutable signed pricing receipt');
             END;
             CREATE TRIGGER IF NOT EXISTS retain_signed_price_receipts
             BEFORE DELETE ON signed_price_receipts BEGIN
                SELECT RAISE(ABORT,'immutable signed pricing receipt');
             END;
             PRAGMA user_version=18;",
        )
        .map_err(|e| format!("schema v18: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 19 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS billing_identities (
                dispatch_id TEXT PRIMARY KEY REFERENCES dispatches(id),
                profile_generation TEXT NOT NULL, native_session_ref TEXT NOT NULL,
                identity_json TEXT NOT NULL, verified_at_ms INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS billing_turn_statements (
                dispatch_id TEXT NOT NULL REFERENCES billing_identities(dispatch_id),
                reservation_turn_id TEXT NOT NULL, revision INTEGER NOT NULL CHECK(revision>0),
                envelope TEXT NOT NULL, received_at_ms INTEGER NOT NULL,
                PRIMARY KEY(dispatch_id,reservation_turn_id,revision)
             );
             CREATE TRIGGER IF NOT EXISTS immutable_billing_identity BEFORE UPDATE ON billing_identities
             BEGIN SELECT RAISE(ABORT,'immutable billing identity'); END;
             CREATE TRIGGER IF NOT EXISTS immutable_billing_statement BEFORE UPDATE ON billing_turn_statements
             BEGIN SELECT RAISE(ABORT,'immutable billing evidence'); END;
             CREATE TRIGGER IF NOT EXISTS retain_billing_statement BEFORE DELETE ON billing_turn_statements
             BEGIN SELECT RAISE(ABORT,'retain billing evidence'); END;
             PRAGMA user_version=19;"
        ).map_err(|e|format!("schema v19: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 20 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS dispatch_billing_pins(
                dispatch_id TEXT NOT NULL REFERENCES dispatches(id),epoch INTEGER NOT NULL,
                profile_generation TEXT NOT NULL,identity_json TEXT NOT NULL,verified_at_ms INTEGER NOT NULL,
                PRIMARY KEY(dispatch_id,epoch));
            CREATE TABLE IF NOT EXISTS automation_billing_pins(
                run_id TEXT PRIMARY KEY REFERENCES runs(id),proof_key TEXT NOT NULL);
            CREATE TRIGGER IF NOT EXISTS immutable_dispatch_billing_pin BEFORE UPDATE ON dispatch_billing_pins
              BEGIN SELECT RAISE(ABORT,'immutable billing reservation'); END;
            CREATE TRIGGER IF NOT EXISTS immutable_automation_billing_pin BEFORE UPDATE ON automation_billing_pins
              BEGIN SELECT RAISE(ABORT,'immutable billing occurrence'); END;
            PRAGMA user_version=20;").map_err(|e|format!("schema v20: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 21 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS managed_history(
            id TEXT PRIMARY KEY, dispatch_id TEXT NOT NULL REFERENCES dispatches(id),
            generation TEXT NOT NULL, relative_path TEXT NOT NULL,
            metadata_json TEXT NOT NULL, archived_at INTEGER NOT NULL,
            intent TEXT UNIQUE, deleted_at INTEGER,
            UNIQUE(dispatch_id,relative_path));
            CREATE INDEX IF NOT EXISTS managed_history_dispatch ON managed_history(dispatch_id,deleted_at);
            PRAGMA user_version=21;").map_err(|e|format!("schema v21: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 22 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS budget_cycle_holds (
                scope_key TEXT NOT NULL,
                next_reset_at_ms INTEGER NOT NULL,
                dispatch_id TEXT NOT NULL,
                turn_id TEXT NOT NULL,
                dispatch_epoch INTEGER NOT NULL CHECK(dispatch_epoch>0),
                closing_state TEXT NOT NULL CHECK(closing_state IN ('reserved','unknown')),
                closing_nano TEXT NOT NULL,
                PRIMARY KEY(scope_key,dispatch_id,turn_id),
                FOREIGN KEY(scope_key,next_reset_at_ms)
                    REFERENCES budget_cycle_rollovers(scope_key,next_reset_at_ms),
                FOREIGN KEY(scope_key,dispatch_id,turn_id)
                    REFERENCES budget_reservations(scope_key,dispatch_id,turn_id)
            );
            CREATE INDEX IF NOT EXISTS budget_hold_history
                ON budget_cycle_holds(scope_key,next_reset_at_ms);
            CREATE TRIGGER IF NOT EXISTS budget_hold_no_update BEFORE UPDATE ON budget_cycle_holds
                BEGIN SELECT RAISE(ABORT,'immutable budget hold'); END;
            CREATE TRIGGER IF NOT EXISTS budget_hold_no_delete BEFORE DELETE ON budget_cycle_holds
                BEGIN SELECT RAISE(ABORT,'immutable budget hold'); END;
            PRAGMA user_version=22;",
        )
        .map_err(|e| format!("schema v22: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 23 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS model_turn_ceilings(
                dispatch_id TEXT NOT NULL REFERENCES dispatches(id),turn_id TEXT NOT NULL,
                authority_ref TEXT NOT NULL,proof_digest TEXT NOT NULL,
                request_nano_usd TEXT NOT NULL,max_requests INTEGER NOT NULL CHECK(max_requests BETWEEN 1 AND 16),
                total_nano_usd TEXT NOT NULL,PRIMARY KEY(dispatch_id,turn_id)
            );
            CREATE TABLE IF NOT EXISTS model_charge_breaches(
                dispatch_id TEXT NOT NULL,turn_id TEXT NOT NULL,revision INTEGER NOT NULL,
                authority_ref TEXT NOT NULL,actual_nano_usd TEXT NOT NULL,detected_at INTEGER NOT NULL,
                PRIMARY KEY(dispatch_id,turn_id,revision),
                FOREIGN KEY(dispatch_id,turn_id) REFERENCES model_turn_ceilings(dispatch_id,turn_id),
                FOREIGN KEY(dispatch_id,turn_id,revision) REFERENCES billing_turn_statements(dispatch_id,reservation_turn_id,revision)
            );
            CREATE INDEX IF NOT EXISTS model_breaches_by_authority ON model_charge_breaches(authority_ref);
            CREATE TRIGGER IF NOT EXISTS immutable_model_ceiling BEFORE UPDATE ON model_turn_ceilings
                BEGIN SELECT RAISE(ABORT,'immutable model ceiling'); END;
            CREATE TRIGGER IF NOT EXISTS retain_model_ceiling BEFORE DELETE ON model_turn_ceilings
                BEGIN SELECT RAISE(ABORT,'retain model ceiling'); END;
            CREATE TRIGGER IF NOT EXISTS immutable_model_breach BEFORE UPDATE ON model_charge_breaches
                BEGIN SELECT RAISE(ABORT,'immutable model breach'); END;
            CREATE TRIGGER IF NOT EXISTS retain_model_breach BEFORE DELETE ON model_charge_breaches
                BEGIN SELECT RAISE(ABORT,'retain model breach'); END;
            PRAGMA user_version=23;",
        ).map_err(|e| format!("schema v23: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 24 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS worker_session_receipts (
                operation_id TEXT PRIMARY KEY,
                generation TEXT NOT NULL,task_id TEXT NOT NULL REFERENCES tasks(id),
                dispatch_id TEXT NOT NULL REFERENCES dispatches(id),epoch INTEGER NOT NULL,
                action TEXT NOT NULL,target_digest TEXT NOT NULL CHECK(length(target_digest)=64),
                state TEXT NOT NULL CHECK(state IN ('reading','cancelling','ready','consumed',
                    'revoked','cancelled','unconfirmed','expired','failed','interrupted')),
                started_at INTEGER NOT NULL,updated_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,
                CHECK(expires_at>started_at)
            );
            CREATE INDEX IF NOT EXISTS worker_session_history
                ON worker_session_receipts(generation,dispatch_id,epoch,updated_at);
            CREATE UNIQUE INDEX IF NOT EXISTS exclusive_worker_session
                ON worker_session_receipts(dispatch_id) WHERE state IN ('reading','cancelling','ready');
            CREATE TRIGGER IF NOT EXISTS guard_worker_session BEFORE UPDATE ON worker_session_receipts
            WHEN NEW.operation_id<>OLD.operation_id OR NEW.generation<>OLD.generation
              OR NEW.task_id<>OLD.task_id OR NEW.dispatch_id<>OLD.dispatch_id OR NEW.epoch<>OLD.epoch
              OR NEW.action<>OLD.action OR NEW.target_digest<>OLD.target_digest
              OR NEW.started_at<>OLD.started_at OR NEW.expires_at<>OLD.expires_at
              OR NOT (
                (OLD.state='reading' AND NEW.state IN ('cancelling','ready','failed','expired','revoked','cancelled','unconfirmed','interrupted'))
                OR (OLD.state='cancelling' AND NEW.state IN ('revoked','cancelled','unconfirmed','interrupted','failed'))
                OR (OLD.state='ready' AND NEW.state IN ('revoked','consumed','expired'))
              ) BEGIN SELECT RAISE(ABORT,'stale worker session'); END;
            PRAGMA user_version=24;",
        ).map_err(|e|format!("schema v24: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 25 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS worker_session_failures (
                operation_id TEXT PRIMARY KEY REFERENCES worker_session_receipts(operation_id) ON DELETE CASCADE,
                reason TEXT NOT NULL CHECK(reason IN ('permissions','route'))
            );
            CREATE TRIGGER IF NOT EXISTS require_failed_session BEFORE INSERT ON worker_session_failures
              WHEN NOT EXISTS (SELECT 1 FROM worker_session_receipts r
                 WHERE r.operation_id=NEW.operation_id AND r.state='failed')
              BEGIN SELECT RAISE(ABORT,'no matching failed session'); END;
            CREATE TRIGGER IF NOT EXISTS immutable_session_failure BEFORE UPDATE ON worker_session_failures
              BEGIN SELECT RAISE(ABORT,'immutable failure reason'); END;
            PRAGMA user_version=25;"
        ).map_err(|e|format!("schema v25: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 26 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS workspace_jobs(
                operation_id TEXT PRIMARY KEY REFERENCES worker_session_receipts(operation_id) ON DELETE CASCADE,
                recipe TEXT NOT NULL CHECK(recipe IN ('python-bytecode','c-object','cpp-object','rust-metadata','python-tests','node-tests')),
                exit_code INTEGER CHECK(exit_code IS NULL OR (typeof(exit_code)='integer' AND exit_code BETWEEN 0 AND 255))
            );
            CREATE TRIGGER IF NOT EXISTS guard_workspace_job BEFORE INSERT ON workspace_jobs
             WHEN NEW.exit_code IS NOT NULL OR NOT EXISTS (
                 SELECT 1 FROM worker_session_receipts r WHERE r.operation_id=NEW.operation_id
                   AND r.state='reading' AND r.action=CASE WHEN NEW.recipe IN ('python-tests','node-tests')
                       THEN 'workspace.test' ELSE 'workspace.build' END)
             BEGIN SELECT RAISE(ABORT,'unbound workspace job'); END;
            CREATE TRIGGER IF NOT EXISTS seal_workspace_job BEFORE UPDATE ON workspace_jobs
             WHEN OLD.exit_code IS NOT NULL OR NEW.exit_code IS NULL OR OLD.recipe<>NEW.recipe OR OLD.operation_id<>NEW.operation_id
              OR NOT EXISTS (SELECT 1 FROM worker_session_receipts WHERE operation_id=NEW.operation_id AND state='ready')
             BEGIN SELECT RAISE(ABORT,'invalid workspace exit'); END;
            PRAGMA user_version=26;"
        ).map_err(|e|format!("schema v26: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 27 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        // A pre-v27 rollover retained the positive carry but cannot prove
        // the amount of downward corrections acknowledged at that close.
        ensure_column(
            &tx,
            "budget_cycle_rollovers",
            "closing_credit_nano",
            "TEXT",
            false,
            None,
            "ALTER TABLE budget_cycle_rollovers ADD COLUMN closing_credit_nano TEXT
               CHECK(closing_credit_nano IS NULL OR
                 (length(closing_credit_nano) BETWEEN 1 AND 39
                  AND closing_credit_nano NOT GLOB '*[^0-9]*'));",
        )?;
        tx.execute_batch(
            "CREATE TRIGGER IF NOT EXISTS budget_cycle_no_replace BEFORE INSERT ON budget_cycle_rollovers
             WHEN EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=NEW.scope_key
               AND (previous_reset_at_ms=NEW.previous_reset_at_ms OR next_reset_at_ms=NEW.next_reset_at_ms))
             BEGIN SELECT RAISE(ABORT,'immutable budget period'); END;
             PRAGMA user_version=27;"
        ).map_err(|e| format!("schema v27: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    recent::migrate(conn, version)?;
    Ok(())
}

#[test]
fn r139_v24_keeps_unknown_session_failures_unclassified() {
    let db = Connection::open_in_memory().unwrap();
    super::schema::initialize_connection(&db).unwrap();
    db.execute_batch("DROP TABLE worker_session_failures; PRAGMA user_version=24;")
        .unwrap();
    for _ in 0..2 {
        super::schema::initialize_connection(&db).unwrap();
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM worker_session_failures", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
        assert!(
            db.execute(
                "INSERT INTO worker_session_failures VALUES('unknown','permissions')",
                []
            )
            .is_err()
        );
    }
}

#[test]
fn r52_v17_upgrade_is_repeatable_and_does_not_promote_unsigned_history() {
    let db = Connection::open_in_memory().unwrap();
    super::schema::initialize_connection(&db).unwrap();
    db.execute_batch("DROP TABLE signed_price_receipts; PRAGMA user_version=17;")
        .unwrap();
    for _ in 0..2 {
        super::schema::initialize_connection(&db).unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM signed_price_receipts", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0
        );
        db.execute_batch("PRAGMA user_version=17;").unwrap();
    }
    db.execute_batch("PRAGMA user_version=10000;").unwrap();
    assert!(super::schema::initialize_connection(&db).is_err());
    assert!(super::schema::verify_read_only_schema(&db).is_err());
}

#[test]
fn r101_v22_upgrade_creates_empty_charge_guarantees_without_inferring_history() {
    let db = Connection::open_in_memory().unwrap();
    super::schema::initialize_connection(&db).unwrap();
    db.execute_batch(
        "DROP TABLE model_charge_breaches;DROP TABLE model_turn_ceilings;PRAGMA user_version=22;",
    )
    .unwrap();
    for _ in 0..2 {
        super::schema::initialize_connection(&db).unwrap();
        let rows:i64=db.query_row("SELECT (SELECT COUNT(*) FROM model_turn_ceilings)+(SELECT COUNT(*) FROM model_charge_breaches)",[],|r|r.get(0)).unwrap();
        assert_eq!(rows, 0);
        let version: i32 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, super::schema::ORCHESTRATION_SCHEMA_VERSION);
    }
}

#[test]
fn r141_v25_upgrade_does_not_supply_exit_codes_to_unrelated_receipts() {
    let db = Connection::open_in_memory().unwrap();
    super::schema::initialize_connection(&db).unwrap();
    db.execute_batch("DROP TABLE workspace_jobs; PRAGMA user_version=25;")
        .unwrap();
    for _ in 0..2 {
        super::schema::initialize_connection(&db).unwrap();
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM workspace_jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
        for recipe in ["python-bytecode", "node-tests", "shell"] {
            assert!(
                db.execute(
                    "INSERT INTO workspace_jobs VALUES('unknown',?1,NULL)",
                    [recipe]
                )
                .is_err()
            );
        }
    }
}
