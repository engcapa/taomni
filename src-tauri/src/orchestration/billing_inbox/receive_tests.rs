use super::*;
use crate::orchestration::{
    billing_receipts::batch::inbox::receive::AUDIENCE,
    contract::OrchestrationResponse,
    ipc::{cli_pairing, handle_ipc_envelope, valid_cli_frame},
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use uuid::Uuid;

const DOMAIN: &[u8] = b"taomni.billing.delivery.v1\0";

fn digest(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}

struct Case {
    dir: tempfile::TempDir,
    owner: Arc<OrchestrationService>,
    f: Fixture,
    id: String,
    src: Value,
    lease: Value,
}

impl Case {
    fn new() -> Self {
        let f = Fixture::new();
        let (dir, owner, id) = service(&f, true);
        Self::open(dir, Arc::new(owner), f, id)
    }

    fn open(
        dir: tempfile::TempDir,
        owner: Arc<OrchestrationService>,
        f: Fixture,
        id: String,
    ) -> Self {
        let sources =
            || json!({"type":"inbox","generation":"generation-a","action":{"type":"sources"}});
        let src = request(&owner, sources()).unwrap()["items"][0].clone();
        let mut case = Self {
            dir,
            owner,
            f,
            id,
            src,
            lease: Value::Null,
        };
        case.lease = case.call(json!({"type":"open","confirmed":true})).unwrap();
        assert_eq!(case.lease["before"], case.src);
        assert_eq!(case.lease["status"], "listening");
        case
    }

    fn action(&self, operation: Value) -> Value {
        json!({"type":"inbox","generation":"generation-a","action":{
            "type":"receive","sourceRef":self.src["sourceRef"],"after":self.src["headSha256"],"operation":operation
        }})
    }

    fn call(&self, operation: Value) -> Result<Value, OrchestrationError> {
        request(&self.owner, self.action(operation))
    }

    fn step(&self, kind: &str) -> Result<Value, OrchestrationError> {
        self.call(json!({"type":kind,"challenge":self.lease["challenge"]}))
    }

    fn apply(&self, view: &Value, confirmed: bool) -> Result<Value, OrchestrationError> {
        self.call(json!({"type":"apply","review":view["review"],"challenge":self.lease["challenge"],"confirmed":confirmed}))
    }

    fn page(&self) -> String {
        let rows = signed(&self.f, &self.id, 1, 10, 60);
        let manifest = self.f.sign(trust::PAGE_DOMAIN,&json!({
            "identity":self.f.identity(),"profileGeneration":"generation-a","issuedAtMs":120,"sequence":1,
            "previousSha256":self.src["headSha256"],"statementsSha256":rows.iter().map(|v|digest(v)).collect::<Vec<_>>()
        }));
        format!("{manifest}\n{}\n", rows.join("\n"))
    }

    fn proof(&self, page: &str) -> Value {
        json!({"identity":self.f.identity(),"profileGeneration":"generation-a",
            "challenge":self.lease["challenge"],"pageSha256":digest(page),"issuedAtMs":now_ms()})
    }

    fn frame(&self) -> Value {
        let page = self.page();
        json!({
            "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"generation-a",
                "instanceId":self.owner.instance_id(),"capabilities":[cli_pairing(),AUDIENCE],
                "leaseToken":self.f.sign(DOMAIN,&self.proof(&page))},
            "statementDelivery":{"challenge":self.lease["challenge"],"requestId":Uuid::new_v4().to_string(),"page":page}
        })
    }

    fn submit(&self, frame: &Value) -> OrchestrationResponse {
        handle_ipc_envelope(&self.owner, &self.owner.leases, frame, "cli")
    }

    fn ready(&self) -> Value {
        let frame = self.frame();
        assert!(valid_cli_frame(&frame));
        let response = self.submit(&frame);
        assert!(response.ok);
        assert_eq!(response.request_id, frame["statementDelivery"]["requestId"]);
        assert_eq!(
            response.result.unwrap(),
            json!({"status":"received","pageSha256":digest(&self.page())})
        );
        assert_eq!(self.step("status").unwrap()["status"], "received");
        frame
    }
}

#[test]
fn r521_one_issuer_delivery_requires_separate_review_and_one_desktop_confirmation() {
    let c = Case::new();
    let original = snapshot(&c.owner);
    assert_eq!(c.step("status").unwrap(), c.lease);
    let frame = c.ready();
    assert!(!c.submit(&frame).ok);
    let view = c.step("review").unwrap();
    assert_eq!(view["summary"]["totals"]["totalNano"], "70");
    assert_eq!(view["challenge"], c.lease["challenge"]);
    assert_eq!(snapshot(&c.owner), original);
    assert!(!c.dir.path().join("billing-inbox").exists());
    let saved = c.apply(&view, true).unwrap();
    assert_eq!(saved["status"], "applied");
    assert_eq!(saved["summary"], view["summary"]);
    assert_eq!(saved["next"], view["next"]);
    assert_eq!(snapshot(&c.owner)["status"]["settledNano"], "70");
    assert!(!c.submit(&frame).ok);
    assert!(c.apply(&view, true).is_err());
    c.owner
        .with_store(|s| {
            let log: String = s
                .conn
                .query_row(
                    "SELECT result FROM audit_log WHERE policy='billing.delivery.v1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&log).unwrap(),
                json!({"sequence":"1","headSha256":saved["next"]["headSha256"]})
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn r521_only_the_current_primary_window_and_exact_source_can_open_check_or_stop() {
    let c = Case::new();
    assert!(c.call(json!({"type":"open","confirmed":true})).is_err());
    assert!(
        c.call(json!({"type":"stop","challenge":"different"}))
            .is_err()
    );
    let mut stop = c.action(json!({"type":"stop","challenge":c.lease["challenge"]}));
    let epoch = c.owner.capture_request_epoch(COMMAND).unwrap();
    assert!(
        execute(
            &c.owner,
            "secondary",
            epoch,
            serde_json::from_value(stop.clone()).unwrap()
        )
        .is_err()
    );
    for target in ["/generation", "/action/sourceRef", "/action/after"] {
        let mut other = stop.clone();
        *other.pointer_mut(target).unwrap() = json!("other");
        assert!(request(&c.owner, other).is_err());
    }
    stop["action"]["operation"]["path"] = json!("other");
    assert!(serde_json::from_value::<Request>(stop).is_err());
    c.ready();
    assert_eq!(c.step("stop").unwrap()["status"], "stopped");
    assert!(c.call(json!({"type":"open","confirmed":false})).is_err());
}

#[test]
fn r521_signed_leases_never_authorize_commands_receipts_delegation_or_other_channels() {
    let c = Case::new();
    let frame = c.frame();
    for key in [
        "receiptQuery",
        "receiptVerifier",
        "proof",
        "request",
        "other",
    ] {
        let mut mixed = frame.clone();
        mixed[key] = json!({});
        assert!(!valid_cli_frame(&mixed));
        assert!(!c.submit(&mixed).ok);
    }
    for target in [
        "/handshake/instanceId",
        "/handshake/generation",
        "/handshake/protocol",
        "/handshake/capabilities/0",
        "/handshake/capabilities/1",
        "/handshake/leaseToken",
        "/statementDelivery/requestId",
        "/statementDelivery/challenge",
    ] {
        let mut other = frame.clone();
        *other.pointer_mut(target).unwrap() = json!("other");
        let denied = c.submit(&other);
        assert!(!denied.ok);
        assert_eq!(denied.request_id, "denied");
        assert_eq!(
            denied.error.unwrap().message_key,
            "orch.error.billingDeliveryDenied"
        );
    }
    let mut mixed = frame.clone();
    mixed["statementDelivery"]["command"] = json!("budget.set");
    assert!(!c.submit(&mixed).ok);
    assert!(!handle_ipc_envelope(&c.owner, &c.owner.leases, &frame, "external-mcp").ok);
    c.ready();
}

#[test]
fn r521_issuer_must_sign_the_fresh_challenge_original_bytes_and_first_invoice_identity() {
    let c = Case::new();
    let mut frame = c.frame();
    let proof = c.proof(&c.page());
    for (k, v) in [
        ("/issuedAtMs", json!(1)),
        ("/issuedAtMs", json!(now_ms() + 60000)),
        ("/identity/instance", json!("other")),
        ("/identity/account", json!("other")),
        ("/identity/proofId", json!("other-proof")),
        ("/identity/generation", json!(2)),
        ("/profileGeneration", json!("other")),
        ("/challenge", json!("other")),
        ("/pageSha256", json!("0".repeat(64))),
    ] {
        let mut wrong = proof.clone();
        *wrong.pointer_mut(k).unwrap() = v;
        frame["handshake"]["leaseToken"] = json!(c.f.sign(DOMAIN, &wrong));
        assert!(!c.submit(&frame).ok);
    }
    for domain in [
        trust::PAGE_DOMAIN,
        trust::INVOICE_DOMAIN,
        trust::IDENTITY_DOMAIN,
    ] {
        frame["handshake"]["leaseToken"] = json!(c.f.sign(domain, &proof));
        assert!(!c.submit(&frame).ok);
    }
    let mut changed = c.frame();
    changed["statementDelivery"]["page"] = json!(c.page().replace('\n', "\r\n"));
    assert!(!c.submit(&changed).ok);
    c.ready();
}

#[test]
fn r521_a_valid_deposit_signature_cannot_replace_an_invoice_signature_or_page_order() {
    let c = Case::new();
    let page = c.page();
    let lines: Vec<_> = page.lines().collect();
    for raw in [
        format!("{}\n{}\n{}\n", lines[0], lines[2], lines[1]),
        format!("{}\n{}\n", lines[0], lines[1]),
        page.trim_end().to_owned(),
        page.clone() + "\n",
        format!("{}\n{}\n{}\n", "{}".repeat(8193), lines[1], lines[2]),
        " ".repeat(150000),
    ] {
        let mut frame = c.frame();
        frame["handshake"]["leaseToken"] = json!(c.f.sign(DOMAIN, &c.proof(&raw)));
        frame["statementDelivery"]["page"] = json!(raw);
        assert!(!c.submit(&frame).ok);
    }
    c.ready();
}

#[test]
fn r521_revocation_relock_and_writer_replacement_do_not_restore_a_received_page() {
    let c = Case::new();
    let frame = c.ready();
    let view = c.step("review").unwrap();
    c.owner.on_vault_locked(now_ms()).unwrap();
    assert!(!c.submit(&frame).ok);
    c.owner.on_vault_unlocked();
    assert!(c.apply(&view, true).is_err());
    assert!(c.step("status").is_err());
    let mut next = c;
    next.lease = next.call(json!({"type":"open","confirmed":true})).unwrap();
    assert!(!next.submit(&frame).ok);
    next.ready();
    next.f.pin(true);
    assert!(next.step("review").is_err());
    next.f.pin(false);
    assert!(next.step("status").is_err());
    next.lease = next.call(json!({"type":"open","confirmed":true})).unwrap();
    next.ready();
    let previous = next.step("review").unwrap();
    drop(next.owner);
    next.owner =
        Arc::new(OrchestrationService::open_persistent(next.dir.path(), "generation-a").unwrap());
    assert!(!next.submit(&frame).ok);
    assert!(next.apply(&previous, true).is_err());
    assert_eq!(snapshot(&next.owner)["billing_turn_statements"], 0);
}

#[test]
fn r521_an_old_stop_or_review_cannot_consume_a_replacement_and_no_consent_means_no_commit() {
    let mut c = Case::new();
    let old = c.ready();
    let view = c.step("review").unwrap();
    c.step("stop").unwrap();
    let old_challenge = c.lease["challenge"].clone();
    c.lease = c.call(json!({"type":"open","confirmed":true})).unwrap();
    assert!(!c.submit(&old).ok);
    assert!(
        c.call(json!({"type":"stop","challenge":old_challenge}))
            .is_err()
    );
    assert!(c.call(json!({"type":"apply","challenge":old_challenge,"confirmed":true,"review":view["review"]})).is_err());
    c.ready();
    let new = c.step("review").unwrap();
    assert!(c.apply(&new, false).is_err());
    assert!(c.apply(&new, true).is_err());
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
}

#[test]
fn r521_matching_invoices_cannot_exchange_a_manual_and_a_delivery_ticket() {
    let c = Case::new();
    c.ready();
    let view = c.step("review").unwrap();
    let rows = signed(&c.f, &c.id, 1, 10, 60);
    assert!(apply(&c.owner, &rows, &view).is_err());
    let other = review(&c.owner, &rows).unwrap();
    assert!(c.apply(&other, true).is_err());
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
}

#[test]
fn r521_monotonic_expiry_prevents_late_deposits_review_and_accounting() {
    let mut c = Case::new();
    let frame = c.frame();
    c.owner.billing_receiver.elapse();
    assert!(!c.submit(&frame).ok);
    assert!(c.step("status").is_err());
    c.lease = c.call(json!({"type":"open","confirmed":true})).unwrap();
    c.ready();
    let view = c.step("review").unwrap();
    c.owner.billing_receiver.elapse();
    assert!(c.apply(&view, true).is_err());
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
}

#[test]
fn r521_delivery_rolls_back_cursor_receipts_and_budget_together_on_audit_failure() {
    let c = Case::new();
    let original = snapshot(&c.owner);
    c.ready();
    let view = c.step("review").unwrap();
    c.owner.with_store(|s| {
        s.conn.execute_batch("CREATE TRIGGER fail_delivery BEFORE INSERT ON audit_log WHEN NEW.policy='billing.delivery.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
        Ok(())
    }).unwrap();
    assert!(c.apply(&view, true).is_err());
    assert_eq!(snapshot(&c.owner), original);
    assert!(c.step("status").is_err());
    assert!(c.call(json!({"type":"open","confirmed":true})).is_ok());
}

#[path = "receive_hosted.rs"]
mod hosted;

#[path = "pickup_tests.rs"]
mod pickup;
