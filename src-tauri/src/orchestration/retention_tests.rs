use super::*;
use crate::orchestration::contract::{CreateRunParams, ORCHESTRATION_PROTOCOL_V1};

#[path = "retention_window_tests.rs"]
mod window;

const NOW: i64 = 140 * DAY;
fn seeded() -> (OrchestrationStore, String) {
    seed(OrchestrationStore::open_in_memory("g").unwrap())
}

fn seed(mut s: OrchestrationStore) -> (OrchestrationStore, String) {
    let (id, _) = s
        .create_run(
            "desktop-human",
            &CreateRunParams {
                project_id: "repo".into(),
                base_ref: "main".into(),
                objective: "archived".into(),
                lead_agent: "Codex".into(),
                policy_ref: None,
            },
            1,
        )
        .unwrap();
    s.conn
        .execute(
            "INSERT INTO messages(id,run_id,sender_principal,message_type,payload_ref,created_at)
        VALUES('msg',?1,'human','note','old',1),('unread',?1,'human','note','unread',1)",
            [&id],
        )
        .unwrap();
    s.conn.execute("INSERT INTO mailboxes(id,run_id,address_kind,owner_id)VALUES('mb',?1,'direct','human')",[&id]).unwrap();
    s.conn.execute_batch(r#"INSERT INTO deliveries(id,mailbox_id,message_id,mailbox_seq,acked_at,created_at)
        VALUES('first','mb','msg',1,50,1),('second','mb','unread',2,NULL,1);
        INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,state,receipt_json,expires_at,created_at)
        VALUES('g','a','mail.check','req','args','committed','{"deliveries":[{"messageId":"msg","payload":"old"},{"messageId":"unread","payload":"unread"}]}',20,1);"#).unwrap();
    s.conn.execute("INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
        VALUES('effect',?1,'t','d','req','fixture','target','confirmed',1,2)",[&id]).unwrap();
    s.conn.execute("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)VALUES('effect','owner','policy','allow','confirmed',1)",[]).unwrap();
    s.archive_run(&id, 90 * DAY).unwrap();
    (s, id)
}

fn submit(
    s: &mut OrchestrationStore,
    window: &str,
    input: Value,
    now: i64,
    epoch: u64,
) -> Result<Value> {
    s.retention(
        &AuthenticatedPrincipal::desktop_human(window, now),
        &OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            command: "run.retention".into(),
            request_id: "test".into(),
            params: input,
        },
        now,
        epoch,
    )
    .map(|(_, value, _, _)| value)
}

fn preview(s: &mut OrchestrationStore, run: &str) -> Value {
    let value = submit(
        s,
        "main",
        json!({"mode":"preview","runId":run,"generation":"g"}),
        NOW,
        1,
    )
    .unwrap();
    json!({"mode":"apply","runId":run,"generation":"g","previewId":value["previewId"],"confirm":true})
}

#[test]
fn r57_archived_cleanup_is_bound_to_exact_preview_and_protects_unread_messages() {
    let (mut s, run) = seeded();
    let query = json!({"mode":"preview","runId":run,"generation":"g"});
    let initial = submit(&mut s, "main", query.clone(), 110 * DAY, 1).unwrap();
    assert_eq!(initial["items"].as_array().unwrap().len(), 1);
    assert_eq!(initial["items"][0]["kind"], "audit");
    assert_eq!(
        initial["policy"],
        json!({"contentDays":30,"auditDays":90,"usageDays":92})
    );
    assert!(!initial.to_string().contains("unread"));
    let action = preview(&mut s, &run);
    for (window, now, epoch) in [
        ("other", NOW, 1),
        ("main", NOW, 2),
        ("main", NOW + 300_000, 1),
    ] {
        assert!(submit(&mut s, window, action.clone(), now, epoch).is_err());
    }
    s.conn
        .execute(
            "UPDATE messages SET payload_ref='changed' WHERE id='msg'",
            [],
        )
        .unwrap();
    assert!(submit(&mut s, "main", action, NOW, 1).is_err());
    s.conn
        .execute("UPDATE effects SET state='unknown'", [])
        .unwrap();
    assert!(submit(&mut s, "main", query.clone(), NOW, 1).is_err());
    s.conn
        .execute("UPDATE effects SET state='confirmed'", [])
        .unwrap();
    let action = preview(&mut s, &run);
    let mut rejected = action.clone();
    rejected["confirm"] = json!(false);
    assert!(submit(&mut s, "main", rejected, NOW, 1).is_err());
    let result = submit(&mut s, "main", action.clone(), NOW, 1).unwrap();
    assert_eq!(result["expired"], 2);
    assert!(submit(&mut s, "main", action, NOW, 1).is_err());
    let raw: String = s
        .conn
        .query_row("SELECT receipt_json FROM idempotency_keys", [], |r| {
            r.get(0)
        })
        .unwrap();
    let data: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(data["deliveries"][0]["payload"], "");
    assert_eq!(data["deliveries"][1]["payload"], "unread");
    assert_eq!(
        s.conn
            .query_row(
                "SELECT payload_ref FROM messages WHERE id='unread'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "unread"
    );
    assert_eq!(
        submit(&mut s, "main", query, NOW, 1).unwrap()["items"],
        json!([])
    );
}

#[test]
fn r57_policy_update_is_separate_and_cleanup_rollback_keeps_the_preview() {
    let (mut s, run) = seeded();
    let action = preview(&mut s, &run);
    s.conn.execute_batch("CREATE TRIGGER reject_delete BEFORE DELETE ON audit_log BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert!(submit(&mut s, "main", action.clone(), NOW, 1).is_err());
    assert_eq!(
        s.conn
            .query_row("SELECT payload_ref FROM messages WHERE id='msg'", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        "old"
    );
    let mut update = action.clone();
    update["mode"] = json!("policy");
    update["policy"] = json!({"auditDays":120,"usageDays":180,"contentDays":1});
    assert!(submit(&mut s, "main", update.clone(), NOW, 1).is_err());
    update["policy"]["contentDays"] = json!(60);
    assert_eq!(
        submit(&mut s, "main", update, NOW, 1).unwrap()["expired"],
        0
    );
    assert!(submit(&mut s, "main", action, NOW, 1).is_err());
    let view = submit(
        &mut s,
        "main",
        json!({"mode":"preview","runId":run,"generation":"g"}),
        NOW,
        1,
    )
    .unwrap();
    assert_eq!(view["policy"]["contentDays"], 60);
    assert_eq!(view["items"].as_array().unwrap().len(), 1);
}

#[test]
fn r57_nested_references_current_file_and_unpriced_usage_survive_archived_cleanup() {
    let (mut s, run) = seeded();
    s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('review',?1,'title','Codex','main','{}','[]','completed',1,1)",[&run]).unwrap();
    s.conn.execute_batch(r#"
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at,settled_at,evidence_refs_json)
          VALUES('review-d','review',1,'Codex','env','wt','grants','settled',1,2,'[{"snapshot":"proof"}]');
        INSERT INTO review_snapshots(snapshot_id,task_id,revision,repo_root,base_commit,file_path,base_blob,reviewed_blob,diff_lines_json,created_at)
          VALUES('unused','review',1,'repo','oid','file','a','b','[]',1),
          ('proof','review',2,'repo','oid','file','a','b','[]',2),
          ('sent','review',3,'repo','oid','file','a','b','[]',3),
          ('latest','review',4,'repo','oid','file','a','b','[]',4);
        INSERT INTO handoffs(id,source_task_id,source_revision,target_thread,allowed_item_ids_json,omitted_ranges_json,budget_bytes,delivery_state,created_at,updated_at)
          VALUES('handoff','elsewhere',1,'target','{"allow":[{"items":["msg","sent"]}]}','[]',100,'acked',1,1);
        INSERT INTO usage_records(record_key,source_kind,provider_instance,account_scope,model,session_id,dispatch_id,usage_quality,price_quality,reported_cost_nano,observed_at_ms,updated_at_ms)
          VALUES('paid','claude_jsonl','claude-code','a','model','s','review-d','confirmed','reported','1',1,1),
          ('missing','scanner','provider','a','model','s','review-d','confirmed','unknown',NULL,1,1);
    "#).unwrap();
    let query = json!({"mode":"preview","runId":run,"generation":"g"});
    let view = submit(&mut s, "main", query.clone(), NOW, 1).unwrap();
    assert_eq!(view["protectedSnapshots"], 3);
    assert_eq!(view["protectedUsage"], 1);
    let stale = preview(&mut s, &run);
    s.conn
        .execute(
            "UPDATE usage_records SET cache_write_basis='total' WHERE record_key='paid'",
            [],
        )
        .unwrap();
    assert!(submit(&mut s, "main", stale, NOW, 1).is_err());
    let stale_profile = preview(&mut s, &run);
    s.conn
        .execute(
            "UPDATE usage_records SET messages_speed=2 WHERE record_key='paid'",
            [],
        )
        .unwrap();
    assert!(submit(&mut s, "main", stale_profile, NOW, 1).is_err());
    let action = preview(&mut s, &run);
    s.conn
        .execute("UPDATE dispatches SET state='fenced'", [])
        .unwrap();
    assert!(submit(&mut s, "main", action.clone(), NOW, 1).is_err());
    s.conn
        .execute("UPDATE dispatches SET state='settled',slot_held=1", [])
        .unwrap();
    assert!(submit(&mut s, "main", query.clone(), NOW, 1).is_err());
    s.conn
        .execute("UPDATE dispatches SET slot_held=0", [])
        .unwrap();
    s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,quarantined,created_at)
        VALUES('wt',?1,'review','repo','path','branch','oid',1,1)",[&run]).unwrap();
    assert!(submit(&mut s, "main", query, NOW, 1).is_err());
    s.conn
        .execute("UPDATE worktrees SET quarantined=0", [])
        .unwrap();
    assert!(submit(&mut s, "main", action, NOW, 1).is_err());
    let action = preview(&mut s, &run);
    assert_eq!(
        submit(&mut s, "main", action, NOW, 1).unwrap()["expired"],
        3
    );
    assert!(s.conn.query_row("SELECT (SELECT count(*) FROM review_snapshots WHERE snapshot_id IN ('proof','sent','latest'))=3
      AND NOT EXISTS(SELECT 1 FROM review_snapshots WHERE snapshot_id='unused')
      AND (SELECT payload_ref FROM messages WHERE id='msg')='old'
      AND (SELECT group_concat(record_key) FROM usage_records)='missing'",[],|r|r.get::<_,bool>(0)).unwrap());
}

#[test]
fn r65_restore_only_reapplies_local_exact_deletions_across_repeated_snapshots() {
    let tmp = tempfile::tempdir().unwrap();
    let live = tmp.path().join("live.db");
    let backup = tmp.path().join("snapshot.db");
    let second = tmp.path().join("second.db");
    let (mut s, run) = seed(OrchestrationStore::open(&live, "g").unwrap());
    s.backup_to_path(&backup).unwrap();
    let apply = preview(&mut s, &run);
    submit(&mut s, "main", apply, NOW, 1).unwrap();
    s.backup_to_path(&second).unwrap();
    let local = restore::before_replace(&live).unwrap();
    let message = |db: &rusqlite::Connection| {
        db.query_row("SELECT payload_ref FROM messages WHERE id='msg'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap()
    };
    let audit = |db: &rusqlite::Connection| {
        db.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let scrubbed = rusqlite::Connection::open(&second).unwrap();
    assert_eq!(
        scrubbed
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key GLOB 'retention.erased.v1.*'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let restored = tmp.path().join("restored.db");
    for (edit, expected) in [
        (
            "UPDATE messages SET payload_ref='changed' WHERE id='msg'",
            "changed",
        ),
        (
            "UPDATE deliveries SET acked_at=NULL WHERE message_id='msg'",
            "old",
        ),
        ("SELECT 1", ""),
    ] {
        std::fs::copy(&backup, &restored).unwrap();
        let conn = rusqlite::Connection::open(&restored).unwrap();
        conn.execute_batch(edit).unwrap();
        drop(conn);
        local.after_replace(&restored).unwrap();
        let checked = rusqlite::Connection::open(&restored).unwrap();
        assert_eq!(message(&checked), expected);
        assert_eq!(audit(&checked), 0);
        let unread: String = checked
            .query_row(
                "SELECT payload_ref FROM messages WHERE id='unread'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unread, "unread");
    }
    let repeated = restore::before_replace(&restored).unwrap();
    repeated.after_replace(&backup).unwrap();
    let checked = rusqlite::Connection::open(&backup).unwrap();
    assert_eq!(message(&checked), "");
    assert_eq!(audit(&checked), 0);
    assert!(
        !checked
            .query_row(
                "SELECT receipt_json FROM idempotency_keys WHERE command='mail.check'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap()
            .contains("old")
    );
}

#[test]
fn r71_unresolved_worktree_removal_blocks_archived_retention() {
    let (s, run) = seeded();
    let eligible = || {
        checked_archive(&s.conn, &run, "desktop-human", NOW)
            .unwrap()
            .is_some()
    };
    assert!(eligible());
    s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,created_at)
        VALUES('w',?1,'t','repo','checkout','taomni/fixture','oid',1)",[&run]).unwrap();
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at)
        VALUES('worktree.cleanup.v1.w',json_object('state','pending'),1)",
            [],
        )
        .unwrap();
    assert!(!eligible());
    s.conn.execute("UPDATE settings SET value_json=json_object('state','removed') WHERE key='worktree.cleanup.v1.w'",[]).unwrap();
    assert!(eligible());
}
