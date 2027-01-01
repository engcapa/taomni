//! Local writer and real command dispatch only. No processes or remote destinations.
use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse},
    service::OrchestrationService,
    store::now_ms,
};

#[path = "portable_review_tests.rs"]
mod portable_tests;

struct Fixture {
    svc: OrchestrationService,
    human: AuthenticatedPrincipal,
    run: String,
    source: String,
    target: String,
}

fn invoke(
    svc: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    id: &str,
    command: &str,
    params: Value,
) -> OrchestrationResponse {
    svc.execute(
        actor,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
            command: command.into(),
            params,
        },
    )
}

fn decision(view: &Value, mode: &str) -> Value {
    json!({"handoffId":view["handoffId"],"targetThread":view["targetThread"],
        "runId":view["selection"]["runId"],"previewHash":view["previewHash"],"deliveryMode":mode})
}

impl Fixture {
    fn setup() -> Self {
        let svc = OrchestrationService::open_in_memory("handoff-owner").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let new = |key: &str, action: &str, value: Value, field: &str| {
            let response = invoke(&svc, &human, key, action, value);
            assert!(response.ok, "{response:?}");
            response.result.unwrap()[field]
                .as_str()
                .unwrap()
                .to_string()
        };
        let run = new(
            "run",
            "run.create",
            json!({
                "projectId":"synthetic","baseRef":"main","objective":"local only","leadAgent":"Claude Code"
            }),
            "runId",
        );
        let source = new(
            "src",
            "task.create",
            json!({"runId":run,"title":"private-source-title",
            "agentId":"Claude Code","requestedScope":["worktree:read"]}),
            "taskId",
        );
        let target = new(
            "dst",
            "task.create",
            json!({"runId":run,"title":"Review",
            "agentId":"Codex","requestedScope":["worktree:read"]}),
            "taskId",
        );
        Self {
            svc,
            human,
            run,
            source,
            target,
        }
    }

    fn query(&self) -> Value {
        from_service(&self.svc, &self.run, &self.source, &self.target)
    }

    fn send(&self, key: &str, command: &str, params: Value) -> OrchestrationResponse {
        invoke(&self.svc, &self.human, key, command, params)
    }

    fn review(&self, key: &str) -> Value {
        let r = self.send(key, "handoff.prepare", self.query());
        assert!(r.ok, "{r:?}");
        r.result.unwrap()
    }

    fn confirm(&self, key: &str, preview: &Value, mode: &str) -> OrchestrationResponse {
        self.send(key, "handoff.confirm", decision(preview, mode))
    }

    fn counts(&self) -> (i64, i64, i64) {
        self.svc
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM handoffs),(SELECT COUNT(*) FROM messages),
                    (SELECT COUNT(*) FROM deliveries)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    }

    fn update(&self, sql: &str, id: &str) {
        assert_eq!(
            self.svc
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [id])
                .unwrap(),
            1
        );
    }
}

#[test]
fn r1176_first_review_is_an_exact_subset_of_finite_facts_without_preview_authority_on_observers() {
    let f = Fixture::setup();
    f.update("UPDATE tasks SET failure_reason='private-raw-error',progress_note='private-output' WHERE id=?1",&f.source);
    let mut input = f.query();
    input["fields"] = json!(["operation", "errorCategory"]);
    let r = f.send("review", "handoff.prepare", input.clone());
    assert!(r.ok, "{r:?}");
    let v = r.result.unwrap();
    assert_eq!(v["selection"], input);
    assert_eq!(v["selectedItems"].as_array().unwrap().len(), 2);
    assert_eq!(
        v["selectedItems"][0],
        json!({"itemId":"operation","kind":"task_fact","label":"internal",
        "content":"workspaceRead","priority":1})
    );
    assert_eq!(v["selectedItems"][1]["content"], "unclassified");
    assert_eq!(v["omittedRanges"], json!([]));
    assert_eq!(v["totalBytes"], "workspaceReadunclassified".len());
    assert!(!v.to_string().contains("private-"));
    assert_eq!(f.counts(), (1, 0, 0));
    let store = f.svc.store_guard().unwrap();
    let tasks = store.list_tasks_json(Some(&f.run)).unwrap();
    assert_eq!(
        tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == f.target)
            .unwrap()["handoffTarget"],
        true
    );
    let summary = &tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == f.source)
        .unwrap()["handoff"];
    assert_eq!(summary["fields"], input["fields"]);
    assert_eq!(summary["recipient"], f.target);
    assert!(summary.get("previewHash").is_none() && !summary.to_string().contains("workspaceRead"));
    let cached: String = store
        .conn
        .query_row(
            "SELECT receipt_json FROM idempotency_keys WHERE request_id='review'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&cached).unwrap(),
        json!({"reviewRequired":true})
    );
}

#[test]
fn r1176_never_accepts_caller_content_order_changes_unknown_fields_or_reused_reviews() {
    // The claim must not validate an invalid revision copied from disk,
    // even if the caller's selection contains exactly the same string.
    for (is_target, value) in [(false, 0_i64), (false, -1), (true, 0), (true, -1)] {
        let f = Fixture::setup();
        let id = if is_target { &f.target } else { &f.source };
        let changed = f
            .svc
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE tasks SET revision=?2 WHERE id=?1",
                params![id, value],
            )
            .unwrap();
        assert_eq!(changed, 1);
        let input = f.query();
        let key = if is_target {
            "targetRevision"
        } else {
            "sourceRevision"
        };
        assert_eq!(input[key], value.to_string());
        assert!(!f.send("invalid-revision", "handoff.prepare", input).ok);
        assert_eq!(f.counts(), (0, 0, 0));
    }
    let f = Fixture::setup();
    for (i, (name, value)) in [
        ("items", json!([])),
        ("title", json!("do not forward")),
        ("targetThread", json!(f.source)),
        ("runId", json!("another")),
        ("sourceRevision", json!(1)),
        ("targetRevision", json!("01")),
        ("targetDispatch", json!("*")),
        ("purpose", json!("other")),
        ("fields", json!([])),
        ("fields", json!(["command"])),
        ("fields", json!(["operation", "operation"])),
        ("fields", json!(["taskState", "durationBucket"])),
    ]
    .into_iter()
    .enumerate()
    {
        let mut input = f.query();
        input[name] = value;
        assert!(
            !f.send(&format!("deny-{i}"), "handoff.prepare", input).ok,
            "{name}"
        );
    }
    assert_eq!(f.counts(), (0, 0, 0));
    let first = f.review("first");
    assert!(!f.send("first", "handoff.prepare", f.query()).ok);
    let second = f.review("second");
    assert_ne!(first["handoffId"], second["handoffId"]);
    assert!(!f.confirm("old", &first, "native").ok);
    assert!(!f.confirm("inline", &second, "inline").ok);
    let revoked = f.confirm("withdraw", &second, "revoke");
    assert!(revoked.ok, "{revoked:?}");
    assert_eq!(revoked.result.unwrap()["deliveryState"], "rejected");
    assert!(!f.confirm("reuse", &second, "native").ok);
    assert_eq!(f.counts(), (2, 0, 0));
}

#[test]
fn r1176_one_native_delivery_blocks_duplicate_dispatch_and_binds_mailbox_body() {
    let f = Fixture::setup();
    let preview = f.review("review");
    let sent = f.confirm("queue", &preview, "native");
    assert!(sent.ok, "{sent:?}");
    let receipt = sent.result.unwrap();
    assert_eq!(receipt["deliveryState"], "pending");
    assert_eq!(
        f.confirm("queue", &preview, "native").result,
        Some(receipt.clone())
    );
    assert_eq!(
        f.confirm("again", &preview, "native").error.unwrap().code,
        ErrorCode::EffectUnknown
    );
    assert!(!f.send("prepare-again", "handoff.prepare", f.query()).ok);
    assert_eq!(f.counts(), (1, 1, 1));
    let (target,payload):(String,String)=f.svc.store_guard().unwrap().conn.query_row(
        "SELECT d.mailbox_id,m.payload_ref FROM messages m JOIN deliveries d ON d.message_id=m.id
          WHERE d.id=?1 AND m.message_type='handoff.summary'",
        [receipt["deliveryId"].as_str().unwrap()],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(target, f.target);
    let body: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(body["items"], preview["selectedItems"]);
    assert_eq!(body["purpose"], "diagnose");
    assert_eq!(body["untrustedData"], true);
    for secret in [
        "previewHash",
        "private-",
        "sourceRevision",
        "targetEpoch",
        "consumer",
        "owner",
    ] {
        assert!(!payload.contains(secret), "{secret}");
    }
}

#[test]
fn r1176_principal_role_and_vault_epoch_are_bound_before_preview_and_confirmation() {
    let f = Fixture::setup();
    let p = f.review("owner");
    for i in 0..3 {
        let mut actor = f.human.clone();
        match i {
            0 => actor.channel = "desktop:detached".into(),
            1 => actor.role = PrincipalRole::Worker,
            _ => actor.subject = "other".into(),
        }
        let result = invoke(
            &f.svc,
            &actor,
            &format!("forged-{i}"),
            "handoff.confirm",
            decision(&p, "native"),
        );
        assert!(!result.ok);
        assert!(!invoke(&f.svc, &actor, "owner", "handoff.prepare", f.query()).ok);
        assert!(
            !invoke(
                &f.svc,
                &actor,
                "other-preview",
                "handoff.prepare",
                f.query()
            )
            .ok
        );
    }
    f.svc.on_vault_locked(now_ms()).unwrap();
    assert!(!f.confirm("locked", &p, "native").ok);
    assert!(!f.send("locked-review", "handoff.prepare", f.query()).ok);
    f.svc.on_vault_unlocked();
    assert!(!f.confirm("unlocked", &p, "native").ok);
    assert_eq!(f.counts(), (1, 0, 0));
    let fresh = f.review("fresh");
    assert!(f.confirm("new", &fresh, "native").ok);
}

#[test]
fn r1176_changes_to_either_task_capability_or_mailbox_invalidate_delivery() {
    for (i, (target, assignment)) in [
        (false, "revision=revision+1"),
        (true, "revision=revision+1"),
        (true, "agent_id='Claude Code'"),
        (false, "failure_reason='TIMEOUT'"),
        (true, "attempt_count=1"),
        (true, "role='coordinator'"),
        (true, "spec_json='{\"planOnly\":true}'"),
        (false, "state='failed'"),
        (false, "requested_scope_json='[\"worktree:write\"]'"),
    ]
    .into_iter()
    .enumerate()
    {
        let f = Fixture::setup();
        let view = f.review(&format!("review-{i}"));
        f.update(
            &format!("UPDATE tasks SET {assignment} WHERE id=?1"),
            if target { &f.target } else { &f.source },
        );
        assert!(!f.confirm("stale", &view, "native").ok, "{i}");
        assert_eq!(f.counts(), (1, 0, 0));
    }
    let f = Fixture::setup();
    f.svc
        .store_guard()
        .unwrap()
        .ensure_mailbox(&f.run, &f.target, "direct", &f.target)
        .unwrap();
    let view = f.review("mailbox");
    f.update(
        "UPDATE mailboxes SET consumer_generation=consumer_generation+1 WHERE id=?1",
        &f.target,
    );
    assert!(!f.confirm("recipient-generation", &view, "native").ok);
    f.update(
        "UPDATE mailboxes SET owner_id='another' WHERE id=?1",
        &f.target,
    );
    assert!(!f.send("different-owner", "handoff.prepare", f.query()).ok);
    assert_eq!(f.counts(), (1, 0, 0));
}

#[test]
fn r1176_review_is_short_lived_and_never_crosses_a_restarted_host() {
    let f = Fixture::setup();
    let view = f.review("clock");
    let id = view["handoffId"].as_str().unwrap();
    let hash = view["previewHash"].as_str().unwrap();
    let deadline = view["expiresAtMs"].as_i64().unwrap();
    let owner = Owner {
        instance: f.svc.instance_id(),
        diagnostic_read: None,
        vault: f.svc.vault_epoch(),
    };
    let other = Owner {
        instance: "replacement",
        ..owner
    };
    let mut store = f.svc.store_guard().unwrap();
    for (bound, when) in [
        (owner, deadline - TTL - 1),
        (owner, deadline),
        (other, deadline - 1),
    ] {
        let error = store
            .confirm_and_deliver_handoff(
                PrincipalRole::Human,
                &f.human.subject,
                id,
                &f.target,
                hash,
                "native",
                &f.run,
                when,
                bound,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewStale);
    }
    let (state, delivery, _) = store
        .confirm_and_deliver_handoff(
            PrincipalRole::Human,
            &f.human.subject,
            id,
            &f.target,
            hash,
            "native",
            &f.run,
            deadline - 1,
            owner,
        )
        .unwrap();
    assert_eq!(state, "pending");
    assert!(!delivery.is_empty());
}

#[test]
fn r1176_review_authenticates_its_current_selection_and_persisted_projection() {
    let f = Fixture::setup();
    let view = f.review("review");
    for (name, value) in [
        ("targetThread", json!(f.source)),
        ("previewHash", json!("0".repeat(64))),
        ("runId", json!("another")),
        ("body", json!("added")),
        ("deliveryMode", Value::Null),
    ] {
        let mut input = decision(&view, "native");
        input[name] = value;
        assert!(!f.send(&format!("deny-{name}"), "handoff.confirm", input).ok);
    }
    f.update(
        "UPDATE handoffs SET allowed_item_ids_json=json_set(allowed_item_ids_json,
        '$.selectedItems[0].content','injected') WHERE id=?1",
        view["handoffId"].as_str().unwrap(),
    );
    assert!(!f.confirm("changed", &view, "native").ok);
    assert_eq!(f.counts(), (1, 0, 0));
}

#[test]
fn r1176_positive_active_dispatch_and_fenced_target_are_distinct() {
    let f = Fixture::setup();
    f.send(
        "capacity",
        "settings.update",
        json!({"maxConcurrentSlots":4}),
    );
    let early = f.review("early");
    for _ in 0..2 {
        let claim = f.svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
        f.svc
            .commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
            .unwrap();
    }
    assert!(!f.confirm("old", &early, "native").ok);
    let view = f.review("active");
    let dispatch = view["selection"]["targetDispatch"].as_str().unwrap();
    assert_ne!(dispatch, "new");
    f.update("UPDATE dispatches SET fenced_at=1 WHERE id=?1", dispatch);
    assert!(!f.confirm("fenced", &view, "native").ok);
    assert_eq!(f.counts(), (2, 0, 0));
}

#[test]
fn r1176_duration_and_error_classes_are_bounded_even_with_private_input() {
    for (ms, bucket) in [
        (0, "underMinute"),
        (59_999, "underMinute"),
        (60_000, "oneToTenMinutes"),
        (600_000, "tenToSixtyMinutes"),
        (3_600_000, "hourOrLonger"),
    ] {
        let facts = Facts {
            scope: vec!["db.sql.select".into()],
            elapsed: ms,
            failure: Some("PRIVATE: connection string".into()),
            state: "failed".into(),
        };
        assert_eq!(
            facts.item(Field::DurationBucket, None).unwrap().content,
            bucket
        );
        assert_eq!(
            facts.item(Field::Operation, None).unwrap().content,
            "database"
        );
        assert_eq!(
            facts.item(Field::ErrorCategory, None).unwrap().content,
            "unclassified"
        );
        assert_eq!(
            facts.item(Field::TaskState, None).unwrap().content,
            "failed"
        );
    }
}

#[test]
fn r1176_personal_unknown_or_mixed_authorities_do_not_cross_into_a_coding_task() {
    for (is_source, action) in [
        (true, "mail.read"),
        (true, "voice.transcribe"),
        (true, "future.action"),
        (true, "credentials"),
        (false, "db.describe_table"),
        (false, "calendar.list"),
    ] {
        let f = Fixture::setup();
        let id = if is_source { &f.source } else { &f.target };
        f.svc
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE tasks SET requested_scope_json=?1 WHERE id=?2",
                params![json!(["worktree:read", action]).to_string(), id],
            )
            .unwrap();
        let tasks = f
            .svc
            .store_guard()
            .unwrap()
            .list_tasks_json(Some(&f.run))
            .unwrap();
        let row = tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"].as_str() == Some(id.as_str()))
            .unwrap();
        let key = if is_source {
            "handoffSource"
        } else {
            "handoffTarget"
        };
        assert_eq!(row[key], false, "{action}");
        assert!(
            !f.send("review", "handoff.prepare", f.query()).ok,
            "{action}"
        );
        assert_eq!(f.counts(), (0, 0, 0));
    }
}

#[test]
fn r1176_delivery_is_atomic_even_if_the_mailbox_write_fails() {
    let f = Fixture::setup();
    let view = f.review("review");
    f.svc.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER fail_delivery BEFORE INSERT ON deliveries BEGIN SELECT RAISE(ABORT,'fixture'); END;"
    ).unwrap();
    assert!(!f.confirm("error", &view, "native").ok);
    assert_eq!(f.counts(), (1, 0, 0));
    f.svc
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER fail_delivery")
        .unwrap();
    assert!(f.confirm("recover", &view, "native").ok);
    assert_eq!(f.counts(), (1, 1, 1));
}

#[test]
fn r1896_diagnostic_read_must_fit_the_source_task_and_original_review_window() {
    let f = Fixture::setup();
    f.update(
        r#"UPDATE tasks SET state='running',created_at=1000,updated_at=1001,
            requested_scope_json='["worktree:read","db.postgres.describe"]' WHERE id=?1"#,
        &f.source,
    );
    let mut input = f.query();
    input["fields"] = json!(["readIssue"]);
    let mut receipt = Evidence {
        subscriber: None,
        task: f.source.clone(),
        run: f.run.clone(),
        revision: input["sourceRevision"].as_str().unwrap().parse().unwrap(),
        code: "postgresRoute",
        expires: 91_000,
        source: json!({"dispatchId":"d","operationId":"op"}),
    };
    let mut store = f.svc.store_guard().unwrap();
    for (start, end, ttl) in [
        (json!(999), json!(1001), 90_999),
        (json!(1001), json!(1000), 91_000),
        (json!(1000), json!(1003), 91_000),
        (json!(1000), json!(1001), 91_001),
        (Value::Null, json!(1001), 91_000),
        (json!(1000), json!("1001"), 91_000),
    ] {
        receipt.source["startedAtMs"] = start;
        receipt.source["finishedAtMs"] = end;
        receipt.expires = ttl;
        let owner = Owner {
            instance: "unit",
            vault: 1,
            diagnostic_read: Some(&receipt),
        };
        let error = prepare(&mut store, owner, &f.human.subject, &input, 1002).unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewStale);
    }
    drop(store);
    assert_eq!(f.counts(), (0, 0, 0));
}

#[test]
fn r1897_diagnostic_confirmation_rechecks_creation_even_if_the_read_still_fits() {
    for (action, field, code) in [
        ("db.postgres.describe", "readIssue", "postgresPermissions"),
        ("db.mysql.describe", "mysqlReadIssue", "mysqlRoute"),
        ("db.mariadb.describe", "mariadbReadIssue", "mariadbRoute"),
    ] {
        let f = Fixture::setup();
        let scope = json!(["worktree:read", action]).to_string();
        f.svc.store_guard().unwrap().conn.execute("UPDATE tasks SET state='running',created_at=1000,updated_at=1001,requested_scope_json=?1 WHERE id=?2",
            params![scope, f.source]).unwrap();
        let mut input = f.query();
        input["fields"] = json!([field]);
        let receipt = Evidence {
            subscriber: None,
            task: f.source.clone(),
            run: f.run.clone(),
            revision: input["sourceRevision"].as_str().unwrap().parse().unwrap(),
            code,
            expires: 91_000,
            source: json!({"dispatchId":"d","operationId":"op","startedAtMs":1000,"finishedAtMs":1001}),
        };
        let owner = Owner {
            instance: "unit",
            vault: 1,
            diagnostic_read: Some(&receipt),
        };
        let mut store = f.svc.store_guard().unwrap();
        let view = prepare(&mut store, owner, &f.human.subject, &input, 1002).unwrap();
        assert_eq!(view["selectedItems"][0]["content"], code);
        assert!(view.get("sourceCreatedAt").is_none());
        let id = view["handoffId"].as_str().unwrap();
        let hash = view["previewHash"].as_str().unwrap();
        for created in [999_i64, 1001] {
            store
                .conn
                .execute(
                    "UPDATE tasks SET created_at=?1 WHERE id=?2",
                    params![created, f.source],
                )
                .unwrap();
            let error = store
                .confirm_and_deliver_handoff(
                    PrincipalRole::Human,
                    &f.human.subject,
                    id,
                    &f.target,
                    hash,
                    "native",
                    &f.run,
                    1003,
                    owner,
                )
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::PreviewStale);
        }
        drop(store);
        assert_eq!(f.counts(), (1, 0, 0));

        // Restore the original fixture and explicitly prepare a new review.
        f.update("UPDATE tasks SET created_at=1000 WHERE id=?1", &f.source);
        let mut store = f.svc.store_guard().unwrap();
        let fresh = prepare(&mut store, owner, &f.human.subject, &input, 1004).unwrap();
        let (state, _, _) = store
            .confirm_and_deliver_handoff(
                PrincipalRole::Human,
                &f.human.subject,
                fresh["handoffId"].as_str().unwrap(),
                &f.target,
                fresh["previewHash"].as_str().unwrap(),
                "native",
                &f.run,
                1005,
                owner,
            )
            .unwrap();
        assert_eq!(state, "pending");
        let message: String = store
            .conn
            .query_row(
                "SELECT payload_ref FROM messages WHERE message_type='handoff.summary'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!message.contains("sourceCreatedAt") && !message.contains("sourceRead"));
        assert_eq!(
            serde_json::from_str::<Value>(&message).unwrap()["items"],
            fresh["selectedItems"]
        );
        drop(store);
        assert_eq!(f.counts(), (2, 1, 1));
    }
}
