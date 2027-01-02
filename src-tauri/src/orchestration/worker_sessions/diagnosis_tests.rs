//! Disposable receipt, writer and mailbox only. No socket or subprocess.
use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, OrchestrationRequest},
    handoff_rt::review,
};

#[path = "handoff_outcome_tests.rs"]
mod settlement;

#[path = "maria_diagnosis_tests.rs"]
pub(super) mod maria_columns;
#[path = "mysql_diagnosis_tests.rs"]
pub(super) mod mysql_columns;

fn cmd(f: &Fixture, command: &str, params: Value) -> OrchestrationResponse {
    f.owner.execute(
        &AuthenticatedPrincipal::desktop_human("main", now_ms()),
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: Uuid::new_v4().to_string(),
            command: command.into(),
            params,
        },
    )
}

fn request(f: &Fixture) -> Value {
    let run = f.lease.run_id.as_deref().unwrap();
    let result = cmd(
        f,
        "task.create",
        json!({"runId":run,"title":"Inspect locally",
        "agentId":"Claude Code","requestedScope":["worktree:read"]}),
    );
    assert!(result.ok, "{result:?}");
    let target = result.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut params = review::from_service(&f.owner, run, &f.task, &target);
    params["fields"] = json!(["readIssue"]);
    params
}

fn preview(f: &Fixture, params: &Value) -> Value {
    let result = cmd(f, "handoff.prepare", params.clone());
    assert!(result.ok, "{result:?}");
    let value = result.result.unwrap();
    redacted(&value);
    value
}

fn decide(f: &Fixture, p: &Value, mode: &str) -> OrchestrationResponse {
    cmd(
        f,
        "handoff.confirm",
        json!({"handoffId":p["handoffId"],"targetThread":p["targetThread"],
        "previewHash":p["previewHash"],"runId":p["selection"]["runId"],"deliveryMode":mode}),
    )
}

fn deliveries(f: &Fixture) -> i64 {
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(*) FROM messages
        WHERE message_type='handoff.summary'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_diagnostic_issue_is_a_fixed_code_with_owner_only_provenance() {
    let f = Fixture::new();
    let query = request(&f);
    let op = f.operation();
    op.finish("permissions");
    let p = preview(&f, &query);
    assert_eq!(p["sourceRead"]["operationId"], op.id);
    assert_eq!(p["sourceRead"]["dispatchId"], f.dispatch());
    assert_eq!(p["expiresAtMs"], op.expires);
    assert_eq!(
        p["selectedItems"],
        json!([{"itemId":"readIssue","kind":"read_receipt",
        "content":"postgresPermissions","priority":1,"label":"internal"}])
    );
    let outcome = decide(&f, &p, "native");
    assert!(outcome.ok, "{outcome:?}");
    let receipt = outcome.result.unwrap();
    assert_eq!(receipt["deliveryState"], "pending");
    assert!(!decide(&f, &p, "native").ok);
    assert_eq!(deliveries(&f), 1);
    let payload: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT payload_ref FROM messages WHERE message_type='handoff.summary'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let body: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(body["items"], p["selectedItems"]);
    assert_eq!(body["untrustedData"], true);
    assert_eq!(body["purpose"], "diagnose");
    redacted(&body);
    for marker in [
        &op.id[..],
        f.dispatch(),
        "startedAtMs",
        "finishedAtMs",
        "sourceRead",
        "operationId",
        "geometry",
        "shape_reader",
        "shape_id",
        "localhost",
    ] {
        assert!(!payload.contains(marker), "{marker}");
    }
    consume(&f, &p, &receipt);
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_task_state_and_unclassified_or_cancelled_reads_supply_no_diagnosis() {
    let f = Fixture::new();
    let query = request(&f);
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    for outcome in ["failed", "cancelled", "revoked", "expired", "route"] {
        let op = f.operation();
        if outcome == "route" {
            op.cancel();
        }
        op.finish(outcome);
        assert!(!cmd(&f, "handoff.prepare", query.clone()).ok, "{outcome}");
    }
    let mut task = query;
    task["fields"] = json!(["operation", "taskState"]);
    let p = preview(&f, &task);
    assert!(p.get("sourceRead").is_none());
    assert!(decide(&f, &p, "revoke").ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_only_explicit_diagnosis_can_bind_original_worker_read() {
    let f = Fixture::new();
    let query = request(&f);
    let op = f.operation();
    op.finish("route");
    for (key, value) in [
        ("purpose", json!("review")),
        ("sourceRead", json!({"operationId":op.id})),
        ("operationId", json!(op.id)),
        ("fields", json!(["readIssue", "taskState"])),
        ("fields", json!(["readIssue", "readIssue"])),
    ] {
        let mut wrong = query.clone();
        wrong[key] = value;
        assert!(!cmd(&f, "handoff.prepare", wrong).ok, "{key}");
    }
    let mut facts = query.clone();
    facts["fields"] = json!(["operation", "taskState"]);
    let ordinary = preview(&f, &facts);
    assert!(ordinary.get("sourceRead").is_none());
    assert!(!ordinary.to_string().contains(&op.id));
    facts["fields"] = json!(["operation", "taskState", "readIssue"]);
    let mixed = preview(&f, &facts);
    assert_eq!(mixed["selectedItems"][2]["content"], "postgresRoute");
    assert_eq!(mixed["selectedItems"][1]["kind"], "task_fact");
    assert!(decide(&f, &mixed, "revoke").ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_newer_read_invalidates_preview_including_an_identical_reason() {
    let f = Fixture::new();
    let query = request(&f);
    let old = f.operation();
    old.finish("route");
    let p = preview(&f, &query);
    let next = f.operation();
    assert!(!decide(&f, &p, "native").ok);
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    next.finish("route");
    assert!(!decide(&f, &p, "native").ok);
    let current = preview(&f, &query);
    assert_eq!(current["sourceRead"]["operationId"], next.id);
    assert_ne!(p["previewHash"], current["previewHash"]);
    f.operation().finish("failed");
    assert!(!decide(&f, &current, "native").ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_stored_receipt_alone_cannot_restore_authority_or_cross_a_vault_epoch() {
    let f = Fixture::new();
    let query = request(&f);
    f.operation().finish("permissions");
    let p = preview(&f, &query);
    f.owner.worker_sessions.diagnosis.clear();
    assert!(!decide(&f, &p, "native").ok);
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    f.operation().finish("permissions");
    let p = preview(&f, &query);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(!decide(&f, &p, "native").ok);
    f.owner.on_vault_unlocked();
    assert!(!decide(&f, &p, "native").ok);
    assert!(!cmd(&f, "handoff.prepare", query).ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_confirmation_fails_after_worker_lease_loss() {
    let f = Fixture::new();
    let query = request(&f);
    f.operation().finish("route");
    let p = preview(&f, &query);
    assert!(f.owner.leases.revoke_for_dispatch(f.dispatch()) > 0);
    assert!(!decide(&f, &p, "native").ok);
    assert!(!cmd(&f, "handoff.prepare", query).ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1276_audit_receipt_and_failure_reason_must_match_the_original_write() {
    for sql in [
        "UPDATE audit_log SET actor='detached' WHERE operation_id=?1",
        "UPDATE audit_log SET result='route' WHERE operation_id=?1",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
          SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
        "DELETE FROM worker_session_failures WHERE operation_id=?1",
    ] {
        let f=Fixture::new();
        let query=request(&f);
        let op=f.operation();
        op.finish("permissions");
        let p=preview(&f,&query);
        assert_eq!(f.owner.store_guard().unwrap().conn.execute(sql,[&op.id]).unwrap(),1);
        assert!(!decide(&f,&p,"native").ok,"{sql}");
        assert!(!cmd(&f,"handoff.prepare",query).ok);
        assert_eq!(deliveries(&f),0);
    }
}

fn consume(f: &Fixture, p: &Value, receipt: &Value) {
    let settings = cmd(f, "settings.update", json!({"maxConcurrentSlots":5}));
    assert!(settings.ok, "{settings:?}");
    let target = p["targetThread"].as_str().unwrap();
    let claim = f.owner.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    assert_eq!(claim.task_id, target);
    f.owner
        .commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();
    let lease = f
        .owner
        .leases
        .issue(
            format!("worker:{target}"),
            PrincipalRole::Worker,
            "g",
            f.owner.instance_id(),
            Some(claim.run_id),
            Some(claim.dispatch_id),
            claim.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let invoke = |actor: &ProxyLease, command: &str, params: Value| {
        handle_ipc_envelope(
            &f.owner,
            &f.owner.leases,
            &json!({
                "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":f.owner.instance_id(),
                    "leaseToken":actor.token,"capabilities":["cli",cli_pairing()]},
                "request":{"requestId":Uuid::new_v4().to_string(),"command":command,"protocol":ORCHESTRATION_PROTOCOL_V1,"params":params}
            }),
            "cli",
        )
    };
    let check = json!({"mailboxId":target});
    assert!(!invoke(&f.lease, "mail.check", check.clone()).ok);
    let result = invoke(&lease, "mail.check", check);
    assert!(result.ok, "{result:?}");
    let checked = result.result.unwrap();
    let rows = checked["deliveries"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["deliveryId"], receipt["deliveryId"]);
    redacted(&checked);
    let ack = json!({"mailboxId":target,"deliveryId":receipt["deliveryId"],
        "consumerGeneration":rows[0]["consumerGeneration"]});
    assert!(!invoke(&f.lease, "mail.ack", ack.clone()).ok);
    let result = invoke(&lease, "mail.ack", ack);
    assert!(result.ok, "{result:?}");
    let state: (String, i64) = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT delivery_state,acked_consumer_generation FROM handoffs WHERE id=?1",
            [p["handoffId"].as_str().unwrap()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        state,
        (
            "injected".to_owned(),
            rows[0]["consumerGeneration"].as_i64().unwrap()
        )
    );
    assert_eq!(deliveries(f), 1);
}

// Called by the existing hosted, intentionally overprivileged PostgreSQL
// fixture after the real read failed. The local unit supplies a fixed outcome.
pub(super) fn consume_failure(f: &Fixture, id: &str) {
    let query = request(f);
    let p = preview(f, &query);
    assert_eq!(p["sourceRead"]["operationId"], id);
    assert_eq!(p["selectedItems"][0]["content"], "postgresPermissions");
    let response = decide(f, &p, "native");
    assert!(response.ok, "{response:?}");
    let receipt = response.result.unwrap();
    assert_eq!(receipt["deliveryState"], "pending");
    consume(f, &p, &receipt);
}
