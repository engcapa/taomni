//! SQLite schema and `user_version` migrations for the orchestration store (§3.1).

use rusqlite::Connection;

pub const ORCHESTRATION_SCHEMA_VERSION: i32 = 16;

const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    base_ref TEXT NOT NULL,
    objective TEXT NOT NULL,
    coordinator_principal TEXT NOT NULL,
    lead_agent TEXT NOT NULL,
    policy_version TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    settled_at INTEGER
);

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    parent_task_id TEXT REFERENCES tasks(id),
    title TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    branch TEXT NOT NULL,
    spec_json TEXT NOT NULL,
    requested_scope_json TEXT NOT NULL,
    state TEXT NOT NULL,
    active_dispatch_id TEXT,
    attempt_count INTEGER NOT NULL DEFAULT 0,
    retry_failure_streak INTEGER NOT NULL DEFAULT 0,
    failure_reason TEXT,
    progress_note TEXT,
    ready_seq INTEGER NOT NULL DEFAULT 0,
    depth INTEGER NOT NULL DEFAULT 0,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS task_deps (
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    depends_on_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, depends_on_task_id),
    CHECK (task_id != depends_on_task_id)
);

CREATE TABLE IF NOT EXISTS dispatches (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    attempt_seq INTEGER NOT NULL,
    retry_of TEXT,
    agent_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    worktree_id TEXT NOT NULL,
    depth INTEGER NOT NULL DEFAULT 0,
    grant_set_id TEXT NOT NULL,
    epoch INTEGER NOT NULL DEFAULT 1,
    state TEXT NOT NULL,
    submission TEXT NOT NULL DEFAULT 'prepared',
    outcome TEXT,
    evidence_refs_json TEXT NOT NULL DEFAULT '[]',
    slot_held INTEGER NOT NULL DEFAULT 0,
    fenced_at INTEGER,
    settled_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS task_attempt ON dispatches(task_id, attempt_seq);
CREATE UNIQUE INDEX IF NOT EXISTS live_attempt ON dispatches(task_id)
    WHERE state IN ('starting', 'active', 'stopping');

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    dispatch_id TEXT NOT NULL REFERENCES dispatches(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    version TEXT NOT NULL,
    profile_ref TEXT NOT NULL,
    native_session_ref TEXT,
    thread_ref TEXT,
    workspace_identity TEXT NOT NULL,
    context_generation INTEGER NOT NULL DEFAULT 1,
    brief_ref TEXT,
    brief_revision INTEGER NOT NULL DEFAULT 1,
    submission TEXT NOT NULL DEFAULT 'prepared',
    resume_strategy TEXT NOT NULL DEFAULT 'resident_only',
    last_confirmed_turn TEXT,
    foreground_state TEXT NOT NULL DEFAULT 'idle',
    liveness TEXT NOT NULL DEFAULT 'live',
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS turns (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    provider_turn_id TEXT,
    state TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    ended_at INTEGER
);

CREATE TABLE IF NOT EXISTS questions (
    id TEXT PRIMARY KEY,
    dispatch_id TEXT NOT NULL REFERENCES dispatches(id) ON DELETE CASCADE,
    turn_id TEXT,
    body TEXT NOT NULL,
    allowed_responders_json TEXT NOT NULL,
    deadline_at INTEGER,
    answer_message_id TEXT,
    answer_body TEXT,
    status TEXT NOT NULL,
    escalated_at INTEGER,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS open_question ON questions(dispatch_id) WHERE status = 'open';

CREATE TABLE IF NOT EXISTS question_wakes (
    id TEXT PRIMARY KEY,
    dispatch_id TEXT NOT NULL REFERENCES dispatches(id) ON DELETE CASCADE,
    question_id TEXT NOT NULL REFERENCES questions(id) ON DELETE CASCADE,
    wake_generation INTEGER NOT NULL,
    status TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE(dispatch_id, question_id, wake_generation)
);

CREATE TABLE IF NOT EXISTS resume_queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    dispatch_id TEXT NOT NULL,
    wake_generation INTEGER NOT NULL,
    enqueued_at INTEGER NOT NULL,
    UNIQUE(dispatch_id, wake_generation)
);

CREATE TABLE IF NOT EXISTS mailboxes (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    address_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    consumer_generation INTEGER NOT NULL DEFAULT 1,
    next_seq INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    sender_principal TEXT NOT NULL,
    message_type TEXT NOT NULL,
    reply_to TEXT,
    payload_ref TEXT NOT NULL,
    labels_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS deliveries (
    id TEXT PRIMARY KEY,
    mailbox_id TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    mailbox_seq INTEGER NOT NULL,
    consumer_generation INTEGER NOT NULL DEFAULT 1,
    attempt INTEGER NOT NULL DEFAULT 0,
    lease_until INTEGER,
    acked_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS mailbox_position ON deliveries(mailbox_id, mailbox_seq);
CREATE UNIQUE INDEX IF NOT EXISTS one_delivery ON deliveries(mailbox_id, message_id);

CREATE TABLE IF NOT EXISTS gates (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    state TEXT NOT NULL,
    expires_at INTEGER,
    decision TEXT,
    principal_ref TEXT,
    reason TEXT,
    created_at INTEGER NOT NULL,
    resolved_at INTEGER
);

CREATE TABLE IF NOT EXISTS approvals (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    dispatch_id TEXT NOT NULL,
    target_id TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    state TEXT NOT NULL,
    person_only INTEGER NOT NULL DEFAULT 0,
    owner_label TEXT NOT NULL,
    owner_revision INTEGER NOT NULL DEFAULT 1,
    expires_at INTEGER,
    preview_json TEXT NOT NULL,
    preview_hash TEXT NOT NULL,
    request_binding TEXT NOT NULL,
    decision TEXT,
    principal_ref TEXT,
    reason TEXT,
    consumed_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS grants (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    dispatch_id TEXT,
    parent_grant_id TEXT,
    resource_version TEXT NOT NULL,
    actions_json TEXT NOT NULL,
    labels_json TEXT NOT NULL,
    destinations_json TEXT NOT NULL,
    epoch INTEGER NOT NULL DEFAULT 1,
    revoked_at INTEGER,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS effects (
    operation_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    dispatch_id TEXT NOT NULL,
    request_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    target_ref TEXT NOT NULL,
    state TEXT NOT NULL,
    external_ref TEXT,
    evidence_ref TEXT,
    reconciled_by TEXT,
    reconciled_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS idempotency_keys (
    generation TEXT NOT NULL,
    principal_id TEXT NOT NULL,
    command TEXT NOT NULL,
    request_id TEXT NOT NULL,
    args_hash TEXT NOT NULL,
    state TEXT NOT NULL,
    entity_ref TEXT,
    receipt_json TEXT,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (generation, principal_id, command, request_id)
);

CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    generation TEXT NOT NULL,
    run_id TEXT,
    entity_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    event_type TEXT NOT NULL,
    projection_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    operation_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    policy TEXT NOT NULL,
    decision TEXT NOT NULL,
    result TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS worktrees (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    repo_root TEXT NOT NULL,
    worktree_path TEXT NOT NULL,
    branch TEXT NOT NULL,
    base_commit TEXT NOT NULL,
    owner_dispatch_id TEXT,
    setup_digest TEXT,
    quarantined INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS reviews (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    snapshot_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    base_blob TEXT NOT NULL,
    reviewed_blob TEXT NOT NULL,
    file_path TEXT NOT NULL,
    side TEXT NOT NULL,
    start_line INTEGER NOT NULL,
    end_line INTEGER NOT NULL,
    hunk_hash TEXT NOT NULL,
    body TEXT NOT NULL,
    state TEXT NOT NULL,
    batch_id TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS handoffs (
    id TEXT PRIMARY KEY,
    source_task_id TEXT NOT NULL,
    source_revision INTEGER NOT NULL,
    target_thread TEXT NOT NULL,
    allowed_item_ids_json TEXT NOT NULL,
    omitted_ranges_json TEXT NOT NULL,
    budget_bytes INTEGER NOT NULL,
    delivery_state TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS legacy_migrations (
    source_kind TEXT NOT NULL,
    source_id TEXT NOT NULL,
    source_revision TEXT NOT NULL,
    imported_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    PRIMARY KEY (source_kind, source_id, source_revision)
);

CREATE TABLE IF NOT EXISTS migration_quarantine (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_kind TEXT NOT NULL,
    source_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    quarantined_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
"#;

const SCHEMA_V3: &str = r#"
CREATE TABLE IF NOT EXISTS run_fairness (
    run_id TEXT PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
    last_claimed_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS usage_records (
    record_key TEXT PRIMARY KEY,
    source_kind TEXT NOT NULL,
    provider_instance TEXT NOT NULL,
    account_scope TEXT NOT NULL,
    model TEXT NOT NULL,
    session_id TEXT NOT NULL,
    turn_id TEXT,
    request_id TEXT,
    dispatch_id TEXT,
    category TEXT NOT NULL DEFAULT 'primary',
    input_tokens INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER NOT NULL DEFAULT 0,
    cache_write_5m_tokens INTEGER NOT NULL DEFAULT 0,
    cache_write_1h_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    reasoning_tokens INTEGER NOT NULL DEFAULT 0,
    usage_quality TEXT NOT NULL,
    price_quality TEXT NOT NULL,
    reported_cost_nano TEXT,
    estimated_cost_nano TEXT,
    pricing_version TEXT,
    observed_at_ms INTEGER NOT NULL,
    correction_reason TEXT,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_usage_observed ON usage_records(observed_at_ms);
CREATE INDEX IF NOT EXISTS idx_usage_dispatch ON usage_records(dispatch_id);

CREATE TABLE IF NOT EXISTS usage_scan_cursors (
    account_scope TEXT NOT NULL,
    file_id TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 1,
    byte_offset INTEGER NOT NULL DEFAULT 0,
    prefix_hash TEXT NOT NULL,
    last_cumulative_json TEXT,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (account_scope, file_id)
);

CREATE TABLE IF NOT EXISTS usage_pricing_table (
    pricing_version TEXT PRIMARY KEY,
    fetched_at_ms INTEGER NOT NULL,
    stale_after_ms INTEGER NOT NULL,
    rates_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS budget_reservations (
    scope_key TEXT NOT NULL,
    dispatch_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    limit_nano TEXT NOT NULL,
    reserved_nano TEXT NOT NULL,
    settled_nano TEXT,
    state TEXT NOT NULL,
    reset_at_ms INTEGER,
    warned_80 INTEGER NOT NULL DEFAULT 0,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (scope_key, dispatch_id, turn_id)
);

CREATE TABLE IF NOT EXISTS review_snapshots (
    snapshot_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    repo_root TEXT NOT NULL,
    base_commit TEXT NOT NULL,
    file_path TEXT NOT NULL,
    old_path TEXT,
    base_blob TEXT NOT NULL,
    reviewed_blob TEXT NOT NULL,
    diff_lines_json TEXT NOT NULL,
    viewed_blob TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS automation_triggers (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    owner TEXT NOT NULL,
    project_id TEXT NOT NULL,
    timezone TEXT NOT NULL,
    schedule TEXT NOT NULL,
    config_json TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    last_slot_sec INTEGER,
    next_at_ms INTEGER,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS webhook_deliveries (
    delivery_id TEXT PRIMARY KEY,
    trigger_id TEXT NOT NULL,
    received_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS pr_watches (
    pr_key TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    host TEXT NOT NULL,
    repo_id TEXT NOT NULL,
    pr_number INTEGER NOT NULL,
    head_oid TEXT NOT NULL,
    base_ref TEXT NOT NULL,
    review_cursor TEXT,
    comment_only_streak INTEGER NOT NULL DEFAULT 0,
    consecutive_read_failures INTEGER NOT NULL DEFAULT 0,
    paused INTEGER NOT NULL DEFAULT 0,
    pause_reason TEXT,
    terminated INTEGER NOT NULL DEFAULT 0,
    last_checked_ms INTEGER NOT NULL DEFAULT 0,
    last_full_sweep_ms INTEGER NOT NULL DEFAULT 0,
    etag TEXT,
    updated_at_ms INTEGER NOT NULL
);
"#;

const SCHEMA_V4: &str = r#"
CREATE TABLE IF NOT EXISTS checkpoints (
    ref_name TEXT PRIMARY KEY,
    tree_oid TEXT NOT NULL,
    repo_root TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    completeness TEXT NOT NULL,
    skipped_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_checkpoints_tree ON checkpoints(tree_oid);

CREATE TABLE IF NOT EXISTS races (
    race_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    objective TEXT NOT NULL,
    winner_task_id TEXT,
    contestants_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    settled_at INTEGER
);

CREATE TABLE IF NOT EXISTS db_qualifications (
    target_fingerprint TEXT PRIMARY KEY,
    engine TEXT NOT NULL,
    server_version TEXT NOT NULL,
    connector TEXT NOT NULL,
    principal TEXT NOT NULL,
    read_only_proven INTEGER NOT NULL DEFAULT 0,
    write_rejected INTEGER NOT NULL DEFAULT 0,
    cancel_verified INTEGER NOT NULL DEFAULT 0,
    reconnect_verified INTEGER NOT NULL DEFAULT 0,
    freeform_allowed INTEGER NOT NULL DEFAULT 0,
    verified_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS worktree_artifacts (
    worktree_id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    dispatch_id TEXT NOT NULL,
    artifact_ref TEXT NOT NULL,
    tree_oid TEXT NOT NULL,
    dirty_preserved INTEGER NOT NULL DEFAULT 0,
    snapshot_id TEXT,
    preserved_at_ms INTEGER NOT NULL
);
"#;

const SCHEMA_V5: &str = r#"
CREATE TABLE IF NOT EXISTS budget_blocks (
    task_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    reason TEXT NOT NULL,
    blocked_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS p3_ssh_environments (
    env_id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    port INTEGER NOT NULL DEFAULT 22,
    restricted_account TEXT NOT NULL,
    host_fingerprint TEXT NOT NULL,
    worktree_root TEXT NOT NULL,
    frozen INTEGER NOT NULL DEFAULT 0,
    freeze_reason TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS p3_ssh_executions (
    remote_execution_id TEXT PRIMARY KEY,
    env_id TEXT NOT NULL REFERENCES p3_ssh_environments(env_id),
    run_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    dispatch_id TEXT NOT NULL,
    lease_epoch INTEGER NOT NULL,
    state TEXT NOT NULL,
    liveness TEXT NOT NULL,
    exit_code INTEGER,
    stop_proof_json TEXT,
    expires_at_ms INTEGER NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS p3_im_policies (
    id TEXT PRIMARY KEY,
    platform TEXT NOT NULL,
    allowed_channels_json TEXT NOT NULL,
    allowed_senders_json TEXT NOT NULL,
    approval_senders_json TEXT NOT NULL,
    allowed_templates_json TEXT NOT NULL,
    forward_body_and_attachments INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS p3_im_deliveries (
    platform TEXT NOT NULL,
    channel_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    sender_id TEXT NOT NULL,
    action_kind TEXT NOT NULL,
    result_json TEXT NOT NULL,
    received_at_ms INTEGER NOT NULL,
    PRIMARY KEY (platform, channel_id, message_id)
);

CREATE TABLE IF NOT EXISTS p3_external_mcp_grants (
    grant_id TEXT PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    subject TEXT NOT NULL,
    mode TEXT NOT NULL,
    resource_scope_json TEXT NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    revoked_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL
);
"#;

pub fn initialize_connection(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|e| format!("orchestration store pragma failed: {e}"))?;

    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| format!("failed to read user_version: {e}"))?;

    if version > ORCHESTRATION_SCHEMA_VERSION {
        return Err(format!(
            "orchestration database schema v{version} is newer than supported v{ORCHESTRATION_SCHEMA_VERSION}"
        ));
    }
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)
            .map_err(|e| format!("orchestration schema v1 migration failed: {e}"))?;
    }
    if version < 2 {
        // Older plans lack a verified baseline. Do not infer it from the current HEAD.
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS inspection_pins (
                run_id TEXT PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
                repo_root TEXT NOT NULL,
                base_commit TEXT NOT NULL
            );",
        )
        .map_err(|e| format!("orchestration schema v2 migration failed: {e}"))?;
        tx.pragma_update(None, "user_version", 2)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 3 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(SCHEMA_V3)
            .map_err(|e| format!("orchestration schema v3 migration failed: {e}"))?;
        tx.pragma_update(None, "user_version", 3)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 4 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(SCHEMA_V4)
            .map_err(|e| format!("orchestration schema v4 migration failed: {e}"))?;
        tx.pragma_update(None, "user_version", 4)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 5 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(SCHEMA_V5)
            .map_err(|e| format!("orchestration schema v5 migration failed: {e}"))?;
        for alter in [
            "ALTER TABLE worktree_artifacts ADD COLUMN completeness TEXT NOT NULL DEFAULT 'complete'",
            "ALTER TABLE worktree_artifacts ADD COLUMN skipped_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE worktree_artifacts ADD COLUMN status_fingerprint TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE approvals ADD COLUMN action_binding_json TEXT",
            "ALTER TABLE handoffs ADD COLUMN recipient_ack_at INTEGER",
        ] {
            let _ = tx.execute(alter, []);
        }
        tx.pragma_update(None, "user_version", 5)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 6 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS reservation_turn_links (
                dispatch_id TEXT NOT NULL,
                reservation_turn_id TEXT NOT NULL,
                native_turn_id TEXT,
                native_request_id TEXT,
                created_at_ms INTEGER NOT NULL,
                PRIMARY KEY (dispatch_id, reservation_turn_id)
            );",
        )
        .map_err(|e| format!("orchestration schema v6 table failed: {e}"))?;
        for alter in [
            "ALTER TABLE tasks ADD COLUMN role TEXT NOT NULL DEFAULT 'worker'",
            "ALTER TABLE p3_external_mcp_grants ADD COLUMN created_generation TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE handoffs ADD COLUMN run_id TEXT",
            "ALTER TABLE handoffs ADD COLUMN delivery_id TEXT",
            "ALTER TABLE handoffs ADD COLUMN recipient_dispatch_id TEXT",
            "ALTER TABLE handoffs ADD COLUMN acked_by_principal TEXT",
            "ALTER TABLE handoffs ADD COLUMN acked_consumer_generation INTEGER",
            "ALTER TABLE p3_im_policies ADD COLUMN template_repos_json TEXT NOT NULL DEFAULT '{}'",
            "ALTER TABLE p3_ssh_executions ADD COLUMN remote_command_id TEXT",
            "ALTER TABLE runs ADD COLUMN pinned_repo_root TEXT",
            "ALTER TABLE runs ADD COLUMN pinned_base_commit TEXT",
        ] {
            let _ = tx.execute(alter, []);
        }
        // Backfill authoritative coordinator role for pre-v6 human-created root coordinator tasks.
        let _ = tx.execute(
            "UPDATE tasks SET role = 'coordinator'
             WHERE parent_task_id IS NULL AND json_extract(spec_json, '$.role') = 'coordinator'",
            [],
        );
        tx.pragma_update(None, "user_version", 6)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 7 {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS external_mcp_write_ops (
                approval_id TEXT PRIMARY KEY REFERENCES approvals(id) ON DELETE CASCADE,
                operation_id TEXT NOT NULL UNIQUE,
                grant_id TEXT NOT NULL,
                run_id TEXT NOT NULL,
                task_id TEXT NOT NULL,
                dispatch_id TEXT NOT NULL,
                project_root TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                content_sha256 TEXT NOT NULL,
                content_text TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'proposed',
                bytes_written INTEGER,
                error_message TEXT,
                attempts INTEGER NOT NULL DEFAULT 0,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS reservation_request_links (
                dispatch_id TEXT NOT NULL,
                reservation_turn_id TEXT NOT NULL,
                local_turn_id TEXT NOT NULL DEFAULT '',
                native_turn_id TEXT NOT NULL DEFAULT '',
                provider_request_id TEXT NOT NULL DEFAULT '',
                created_at_ms INTEGER NOT NULL,
                PRIMARY KEY (dispatch_id, reservation_turn_id, local_turn_id, native_turn_id, provider_request_id)
            );
            CREATE INDEX IF NOT EXISTS idx_res_req_links_disp ON reservation_request_links(dispatch_id);
            CREATE INDEX IF NOT EXISTS idx_res_req_links_req ON reservation_request_links(provider_request_id);
            CREATE INDEX IF NOT EXISTS p3_ssh_unsettled_lookup
                ON p3_ssh_executions(task_id) WHERE liveness != 'exited_reclaimed';",
        )
        .map_err(|e| format!("orchestration schema v7 tables failed: {e}"))?;
        for alter in [
            "ALTER TABLE approvals ADD COLUMN command TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE approvals ADD COLUMN canonical_args_json TEXT",
            "ALTER TABLE p3_ssh_environments ADD COLUMN credential_vault_ref TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE p3_ssh_environments ADD COLUMN remote_executor_path TEXT NOT NULL DEFAULT 'taomni-remote-exec'",
            "ALTER TABLE p3_ssh_environments ADD COLUMN remote_executor_contract TEXT NOT NULL DEFAULT 'taomni-remote-exec.v1'",
        ] {
            tx.execute(alter, [])
                .map_err(|e| format!("schema v7 {alter}: {e}"))?;
        }
        tx.execute(
            "UPDATE approvals SET command = COALESCE(json_extract(action_binding_json, '$.command'), '')
             WHERE command = '' AND action_binding_json IS NOT NULL",
            [],
        ).map_err(|e| e.to_string())?;
        tx.pragma_update(None, "user_version", 7)
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if version < 8 {
        super::upgrade::migrate_v8(conn)?;
    }
    if version < 9 {
        super::upgrade::migrate_v9(conn)?;
    }
    if version < 10 {
        super::upgrade::migrate_v10(conn)?;
    }
    if version < 11 {
        super::upgrade::migrate_v11(conn)?;
    }
    if version < 12 {
        super::upgrade::migrate_v12(conn)?;
    }
    if version < 13 {
        super::upgrade::migrate_v13(conn)?;
    }
    if version < 14 {
        super::upgrade::migrate_v14(conn)?;
    }
    if version < 15 {
        super::upgrade::migrate_v15(conn)?;
    }
    if version < 16 {
        super::upgrade::migrate_v16(conn)?;
    }
    Ok(())
}

pub fn verify_read_only_schema(conn: &Connection) -> Result<(), String> {
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| format!("failed to read user_version: {e}"))?;
    if version > ORCHESTRATION_SCHEMA_VERSION {
        return Err(format!(
            "orchestration database schema v{version} is newer than supported v{ORCHESTRATION_SCHEMA_VERSION}"
        ));
    }
    Ok(())
}
