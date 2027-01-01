//! Writer transactions with an in-memory store only. No external worker,
//! network, process, credentials, host repository or native IPC.
use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse, PrincipalRole, SendMailParams},
    handoff_rt::review,
    service::OrchestrationService,
    store::now_ms,
};

fn call(
    s: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    id: &str,
    cmd: &str,
    params: Value,
) -> OrchestrationResponse {
    s.execute(
        actor,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
            command: cmd.into(),
            params,
        },
    )
}

fn success(response: OrchestrationResponse) -> Value {
    assert!(response.ok, "{response:?}");
    response.result.unwrap()
}

struct Fixture {
    svc: OrchestrationService,
    worker: AuthenticatedPrincipal,
    mailbox: String,
    handoff: String,
    delivery: String,
}

impl Fixture {
    fn new(ready: bool) -> Self {
        let svc = OrchestrationService::open_in_memory("g-release").unwrap();
        let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let owner = |id: &str, cmd: &str, p: Value| success(call(&svc, &actor, id, cmd, p));
        let run = owner(
            "run",
            "run.create",
            json!({"projectId":"demo","baseRef":"main",
           "leadAgent":"Claude Code","objective":"synthetic review"}),
        )["runId"]
            .as_str()
            .unwrap()
            .to_owned();
        let create = |key: &str, agent: &str| {
            owner(
                key,
                "task.create",
                json!({"runId":run,"title":key,
            "agentId":agent,"requestedScope":["worktree:read"]}),
            )["taskId"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let mailbox = create("target", "Codex");
        let source = create("source", "Claude Code");
        let claim = || {
            let c = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
            assert_eq!(c.task_id, mailbox);
            svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
                .unwrap();
            c
        };
        let active = (!ready).then(claim);
        let preview = owner(
            "review",
            "handoff.prepare",
            review::from_service(&svc, &run, &source, &mailbox),
        );
        let handoff = preview["handoffId"].as_str().unwrap().to_owned();
        let confirmed = owner(
            "confirm",
            "handoff.confirm",
            json!({
               "handoffId":handoff,"targetThread":mailbox,"deliveryMode":"native",
               "runId":run,"previewHash":preview["previewHash"]
            }),
        );
        let delivery = confirmed["deliveryId"].as_str().unwrap().to_owned();
        let c = active.unwrap_or_else(claim);
        let worker = AuthenticatedPrincipal {
            subject: format!("worker:{mailbox}"),
            role: PrincipalRole::Worker,
            channel: "local-ipc".into(),
            device_id: None,
            run_id: Some(run),
            dispatch_id: Some(c.dispatch_id),
            epoch: Some(c.epoch as u64),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        Self {
            svc,
            worker,
            mailbox,
            handoff,
            delivery,
        }
    }

    fn check(&self, key: &str) -> OrchestrationResponse {
        call(
            &self.svc,
            &self.worker,
            key,
            "mail.check",
            json!({"mailboxId":self.mailbox,"leaseMs":300000}),
        )
    }

    fn ack(&self, key: &str, generation: i64) -> OrchestrationResponse {
        call(
            &self.svc,
            &self.worker,
            key,
            "mail.ack",
            json!({
                "mailboxId":self.mailbox,"deliveryId":self.delivery,"consumerGeneration":generation,
            }),
        )
    }

    fn confirm(&self, key: &str, generation: i64) -> OrchestrationResponse {
        call(
            &self.svc,
            &self.worker,
            key,
            "handoff.ack",
            json!({
                "recipientThread":self.mailbox,"deliveryId":self.delivery,
                "handoffId":self.handoff,"consumerGeneration":generation,
            }),
        )
    }

    fn edit(&self, sql: &str) {
        self.svc
            .commit(|s| {
                s.conn.execute_batch(sql).unwrap();
                Ok(())
            })
            .unwrap();
    }

    fn status(&self) -> (String, i64, i64) {
        self.svc
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT h.delivery_state,d.attempt,d.acked_at IS NOT NULL FROM handoffs h
           JOIN deliveries d ON d.id=h.delivery_id WHERE h.id=?1",
                [&self.handoff],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    }

    fn rotate(&self) {
        self.svc
            .commit(|s| s.rotate_mailbox_consumer(&self.mailbox))
            .unwrap();
    }

    fn stored(&self) -> Value {
        let json: String = self
            .svc
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT allowed_item_ids_json FROM handoffs WHERE id=?1",
                [&self.handoff],
                |r| r.get(0),
            )
            .unwrap();
        serde_json::from_str(&json).unwrap()
    }
}

#[test]
fn r2506_ready_first_claim_and_same_consumer_renewal_keep_confirmation_idempotent() {
    let mut f = Fixture::new(true);
    let preview = f.stored();
    let first = success(f.check("read"));
    assert_eq!(first["deliveries"][0]["deliveryId"], f.delivery);
    assert!(!first.to_string().contains("targetAuthority"));
    assert!(!first.to_string().contains("leaseBinding"));
    let mut stored = f.stored();
    assert!(
        stored
            .as_object_mut()
            .unwrap()
            .remove("leaseBinding")
            .is_some()
    );
    assert_eq!(stored, preview);
    f.worker.authenticated_at_ms += 1;
    assert_eq!(success(f.check("read")), first);
    assert_eq!(success(f.ack("consume", 1))["acked"], true);
    assert_eq!(success(f.ack("again", 1))["acked"], false);
    let receipt = success(f.confirm("confirm-one", 1));
    assert_eq!(receipt["deliveryState"], "injected");
    assert_eq!(success(f.confirm("confirm-two", 1)), receipt);
    assert_eq!(success(f.confirm("confirm-one", 1)), receipt);
    assert_eq!(f.status(), ("injected".into(), 1, 1));
    assert_eq!(success(f.check("fresh"))["deliveries"], json!([]));
}

#[test]
fn r2506_ready_recipient_cannot_exchange_its_first_grant_after_lease() {
    let f = Fixture::new(true);
    assert_eq!(
        success(f.check("original"))["deliveries"][0]["deliveryId"],
        f.delivery
    );
    f.edit("UPDATE grants SET id='replacement'; UPDATE dispatches SET grant_set_id='replacement'");
    assert!(!f.check("original").ok);
    assert!(!f.ack("swapped", 1).ok);
    f.edit("UPDATE deliveries SET lease_until=0");
    assert_eq!(success(f.check("try-again"))["deliveries"], json!([]));
    assert_eq!(f.status(), ("pending".into(), 1, 0));
}

#[test]
fn r2507_receipt_and_mailbox_lease_rollback_together_if_delivery_write_is_ignored() {
    let f = Fixture::new(false);
    let before = f.stored();
    f.edit(
        "CREATE TEMP TRIGGER skip_delivery BEFORE UPDATE OF attempt ON deliveries
            BEGIN SELECT RAISE(IGNORE); END;",
    );
    assert!(!f.check("atomic").ok);
    assert_eq!(f.stored(), before);
    assert_eq!(f.status(), ("pending".into(), 0, 0));
    f.edit("DROP TRIGGER skip_delivery");
    assert_eq!(
        success(f.check("atomic"))["deliveries"][0]["deliveryId"],
        f.delivery
    );
    assert_eq!(f.status(), ("pending".into(), 1, 0));
}

#[test]
fn r2509_legacy_pending_lease_requires_a_live_checkout_without_rewriting_approval() {
    let f = Fixture::new(false);
    let mut old = f.stored();
    let proof = old["review"].as_object_mut().unwrap();
    proof.remove("sender");
    proof.remove("targetAuthority");
    let selection = &old["review"]["selection"];
    let items: Vec<HandoffItem> = serde_json::from_value(old["selectedItems"].clone()).unwrap();
    old["previewHash"] = json!(compute_handoff_hash(
        &f.handoff,
        selection["sourceTaskId"].as_str().unwrap(),
        selection["sourceRevision"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
        &f.mailbox,
        &items,
        Some(&old["review"])
    ));
    f.svc
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE handoffs SET allowed_item_ids_json=?1",
                    [old.to_string()],
                )
                .unwrap();
            s.conn
                .execute("UPDATE deliveries SET attempt=1,lease_until=0", [])
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(!f.ack("missing", 1).ok);
    assert_eq!(f.status(), ("pending".into(), 1, 0));
    let expected = success(f.check("legacy"));
    assert_eq!(expected["deliveries"][0]["deliveryId"], f.delivery);
    assert_eq!(expected["deliveries"][0]["redelivered"], true);
    assert_eq!(f.stored()["previewHash"], old["previewHash"]);
    assert_eq!(success(f.ack("consume", 1))["acked"], true);
    assert_eq!(f.status(), ("injected".into(), 2, 1));
}

#[test]
fn r2507_only_verified_rows_lease_without_starving_ordinary_mail() {
    let f = Fixture::new(false);
    f.svc
        .commit(|s| {
            for body in ["spoofed", "ordinary"] {
                s.send_mail(
                    "test-worker",
                    &SendMailParams {
                        run_id: f.worker.run_id.clone().unwrap(),
                        mailbox_id: f.mailbox.clone(),
                        recipients: vec![],
                        message_type: "note".into(),
                        body: body.into(),
                        reply_to: None,
                    },
                    now_ms(),
                )?;
            }
            Ok(())
        })
        .unwrap();
    f.edit(
        "UPDATE messages SET message_type='handoff.summary' WHERE payload_ref='spoofed';
            UPDATE grants SET revoked_at=1",
    );
    let rows = success(f.check("mixed"));
    assert_eq!(rows["deliveries"].as_array().unwrap().len(), 1);
    let ordinary = &rows["deliveries"][0];
    assert_eq!(ordinary["payload"], "ordinary");
    assert_eq!(f.status(), ("pending".into(), 0, 0));
    assert_eq!(success(f.check("mixed")), rows);
    let ack = call(
        &f.svc,
        &f.worker,
        "ordinary",
        "mail.ack",
        json!({
              "mailboxId":f.mailbox,"deliveryId":ordinary["deliveryId"],"consumerGeneration":1
        }),
    );
    assert_eq!(success(ack)["acked"], true);
    assert_eq!(success(f.check("again"))["deliveries"], json!([]));
}

#[test]
fn r2508_frozen_delivery_and_live_authority_block_both_replay_and_ack_without_partial_consumption()
{
    for sql in [
        "UPDATE grants SET revoked_at=1",
        "UPDATE grants SET expires_at=1",
        "UPDATE grants SET resource_version='changed'",
        "UPDATE grants SET actions_json='[]'",
        "UPDATE grants SET labels_json='[\"public\"]'",
        "UPDATE grants SET destinations_json='[\"local\"]'",
        "UPDATE grants SET actions_json='[]'; UPDATE tasks SET requested_scope_json='[]'",
        "UPDATE messages SET payload_ref='forged'",
        "UPDATE handoffs SET source_revision=source_revision+1",
        "UPDATE handoffs SET allowed_item_ids_json=json_set(allowed_item_ids_json,'$.review.consumer','3')",
        "UPDATE handoffs SET delivery_id=NULL",
        "DELETE FROM events WHERE event_type='handoff.pending'",
    ] {
        let f = Fixture::new(false);
        let original = success(f.check("read"));
        assert_eq!(original["deliveries"][0]["deliveryId"], f.delivery);
        f.edit(sql);
        assert!(!f.check("read").ok, "{sql}");
        assert!(!f.ack("ack", 1).ok, "{sql}");
        let unconsumed: bool = f
            .svc
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT d.acked_at IS NULL AND d.attempt=1 AND h.delivery_state='pending'
             FROM deliveries d,handoffs h WHERE d.id=?1 AND h.id=?2",
                [&f.delivery, &f.handoff],
                |r| r.get(0),
            )
            .unwrap();
        assert!(unconsumed, "{sql}");
        f.edit("UPDATE deliveries SET lease_until=0");
        assert_eq!(success(f.check("later"))["deliveries"], json!([]), "{sql}");
    }
}

#[test]
fn r2509_rotation_requires_a_new_check_and_never_releases_an_older_cached_lease_or_ack() {
    let f = Fixture::new(false);
    let first = success(f.check("original"));
    assert_eq!(first["deliveries"][0]["consumerGeneration"], 1);
    f.rotate();
    assert!(!f.check("original").ok);
    assert!(!f.ack("premature", 2).ok);
    let rotated = success(f.check("renewed"));
    assert_eq!(rotated["deliveries"][0]["deliveryId"], f.delivery);
    assert_eq!(rotated["deliveries"][0]["consumerGeneration"], 2);
    assert_eq!(rotated["deliveries"][0]["redelivered"], true);
    assert!(!f.check("original").ok);
    assert_eq!(success(f.ack("accept", 2))["acked"], true);
    assert_eq!(
        success(f.confirm("confirmed", 2))["deliveryState"],
        "injected"
    );
    f.rotate();
    assert!(!f.ack("accept", 2).ok);
    assert!(!f.confirm("confirmed", 2).ok);
    assert_eq!(f.status(), ("injected".into(), 2, 1));
}

#[test]
fn r2510_no_dispatch_epoch_or_grant_substitution_even_with_a_current_mailbox() {
    for (ready, sql) in [
        (
            true,
            "DELETE FROM events WHERE event_type='dispatch.claimed'",
        ),
        (
            true,
            "UPDATE grants SET actions_json='[]'; UPDATE tasks SET requested_scope_json='[]'",
        ),
        (false, "UPDATE dispatches SET epoch=2"),
        (
            false,
            "UPDATE dispatches SET agent_id='Claude Code'; UPDATE tasks SET agent_id='Claude Code'",
        ),
        (
            false,
            "UPDATE grants SET id='substitute'; UPDATE dispatches SET grant_set_id='substitute'",
        ),
    ] {
        let mut f = Fixture::new(ready);
        f.rotate();
        f.edit(sql);
        if sql.contains("epoch=2") {
            f.worker.epoch = Some(2);
        }
        assert_eq!(success(f.check("lost"))["deliveries"], json!([]), "{sql}");
        assert_eq!(f.status(), ("pending".into(), 0, 0));
    }
}
