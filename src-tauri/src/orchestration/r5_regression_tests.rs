/// Parse the single-quoted and escaped words emitted by the SSH transport, without executing a shell.
pub(super) fn ssh_argv(command: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            '\\' if !quoted => word.push(chars.next().expect("trailing escape")),
            c if c.is_whitespace() && !quoted => args.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    assert!(!quoted);
    args.push(word);
    args
}

use super::store::{OrchestrationStore, schema};
use super::usage_ledger::CanonicalUsageInput;

#[test]
fn multiple_legacy_ssh_receipts_survive_upgrade_and_fence_starts() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    schema::initialize_connection(&db).unwrap();
    db.execute_batch("DROP TRIGGER guard_ssh_start;
        DROP TRIGGER redact_closed_writes;
        DROP TRIGGER redact_revoked_writes;
        ALTER TABLE approvals DROP COLUMN command;
        ALTER TABLE approvals DROP COLUMN canonical_args_json;
        ALTER TABLE p3_ssh_environments DROP COLUMN credential_vault_ref;
        ALTER TABLE p3_ssh_environments DROP COLUMN remote_executor_path;
        ALTER TABLE p3_ssh_environments DROP COLUMN remote_executor_contract;
        DROP INDEX mobile_handovers_device;
        ALTER TABLE mobile_handovers DROP COLUMN device_epoch;
        ALTER TABLE mobile_handovers DROP COLUMN direction;
        PRAGMA user_version=6;
        INSERT INTO p3_ssh_environments VALUES('env','example',22,'worker','key','/repo',0,NULL,1,1);").unwrap();
    let insert =
        "INSERT INTO p3_ssh_executions(remote_execution_id,env_id,run_id,task_id,dispatch_id,
        lease_epoch,state,liveness,expires_at_ms,created_at_ms,updated_at_ms)
        VALUES(?1,'env','r','t','d',1,'running','live',99,1,1)";
    for id in ["first", "second"] {
        db.execute(insert, [id]).unwrap();
    }
    schema::initialize_connection(&db).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM p3_ssh_executions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    for id in ["first", "second"] {
        assert!(db.execute(insert, ["third"]).is_err());
        db.execute(
            "UPDATE p3_ssh_executions SET liveness='exited_reclaimed' WHERE remote_execution_id=?1",
            [id],
        )
        .unwrap();
    }
    db.execute(insert, ["third"]).unwrap();
}

#[test]
fn usage_never_crosses_accounts_or_inflates_corrected_totals() {
    let mut store = OrchestrationStore::open_in_memory("test").unwrap();
    store.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('r','p','main','o','human','Codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('t','r','test','Codex','b','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
        VALUES('d','t',1,'Codex','local','wt','g','active',1);
        INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('s','d','codex','1','A','same','wt',1);").unwrap();
    let mut row = CanonicalUsageInput {
        record_key: "one".into(),
        source_kind: "realtime_provisional".into(),
        provider_instance: "codex".into(),
        account_scope: "B".into(),
        model: "gpt-5-codex".into(),
        session_id: "same".into(),
        turn_id: Some("1".into()),
        request_id: Some("req".into()),
        dispatch_id: None,
        category: "primary".into(),
        non_cached_input: 100,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 0,
        reasoning: 0,
        usage_quality: "provisional".into(),
        reported_cost_nano: None,
        observed_at_ms: 1,
        correction_reason: None,
    };
    store.upsert_canonical_usage(&row, 1).unwrap();
    store
        .backfill_usage_dispatch_attribution("same", "d", 2)
        .unwrap();
    store.reconcile_all_settled_dispatch_budgets(3).unwrap();
    assert!(
        store
            .conn
            .query_row("SELECT dispatch_id IS NULL FROM usage_records", [], |r| {
                r.get::<_, bool>(0)
            })
            .unwrap()
    );
    row.account_scope = "A".into();
    assert!(
        store.upsert_canonical_usage(&row, 4).is_err(),
        "conflicting account cannot overwrite the same record key"
    );
    row.record_key = "two".into();
    store.upsert_canonical_usage(&row, 4).unwrap();
    row.usage_quality = "confirmed".into();
    row.source_kind = "codex_jsonl".into();
    row.record_key = "confirmed".into();
    row.non_cached_input = 50;
    store.upsert_canonical_usage(&row, 5).unwrap();
    let stored: (String, i64) = store
        .conn
        .query_row(
            "SELECT dispatch_id,input_tokens FROM usage_records WHERE account_scope='A'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, ("d".into(), 50));
}

#[cfg(unix)]
#[test]
fn git_paths_keep_backslashes_and_reject_invalid_bytes() {
    use super::checkpoint_git::{parse_nul_paths, parse_porcelain_z_paths};
    assert_eq!(parse_nul_paths(b"a\\b\0a/b\0").unwrap(), ["a\\b", "a/b"]);
    assert!(parse_nul_paths(b"a\xff\0").is_err());
    assert!(parse_porcelain_z_paths(b"R  valid\0old\xff\0").is_err());
}
