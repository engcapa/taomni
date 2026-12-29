use super::*;
use crate::orchestration::billing_receipts::batch::inbox::receive::PICKUP;

const CLAIM: &[u8] = b"taomni.billing.pickup.v1\0";

pub(super) fn allow_pickup() {
    trust::TEST_ISSUERS.with(|slot| {
        let mut config: Value = serde_json::from_str(slot.borrow().as_ref().unwrap()).unwrap();
        config[0]["canRequestDelivery"] = json!(true);
        *slot.borrow_mut() = Some(config.to_string());
    });
}

fn open(c: &Case) -> Result<Value, OrchestrationError> {
    c.call(json!({"type":"openIssuer","confirmed":true,"allowPickup":true}))
}

fn prepared() -> Case {
    let mut c = Case::new();
    c.step("stop").unwrap();
    allow_pickup();
    assert_eq!(c.call(json!({"type":"options"})).unwrap()["pickup"], true);
    c.lease = open(&c).unwrap();
    assert_eq!(c.lease["pickup"], json!({"status":"waiting"}));
    c
}

fn claim(c: &Case) -> Value {
    json!({"identity":c.f.identity(),"profileGeneration":"generation-a",
        "requestId":Uuid::new_v4().to_string(),"sequence":1,"previousSha256":"0".repeat(64),
        "pageSha256":digest(&c.page()),"issuedAtMs":now_ms()})
}

fn signed_request(c: &Case, value: &Value) -> Value {
    json!({"handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,
        "instanceId":c.owner.instance_id(),"generation":"generation-a",
        "capabilities":[cli_pairing(),PICKUP],"leaseToken":c.f.sign(CLAIM,value)},
        "statementPickup":{"requestId":value["requestId"]}})
}

fn release(c: &Case) -> Value {
    let frame = signed_request(c, &claim(c));
    assert!(valid_cli_frame(&frame));
    let reply = c.submit(&frame);
    assert!(reply.ok);
    assert_eq!(reply.request_id, frame["statementPickup"]["requestId"]);
    assert_eq!(
        reply.result.unwrap(),
        json!({"status":"issued","challenge":c.lease["challenge"],
        "issuedAtMs":c.lease["issuedAtMs"],"expiresAtMs":c.lease["expiresAtMs"],
        "proofSha256":digest(frame["handshake"]["leaseToken"].as_str().unwrap())})
    );
    frame
}

#[test]
fn r531_issuer_permission_is_distinct_from_a_charge_guarantee_and_user_permission() {
    let c = Case::new();
    c.step("stop").unwrap();
    assert_eq!(c.call(json!({"type":"options"})).unwrap()["pickup"], false);
    assert!(open(&c).is_err());
    trust::TEST_ISSUERS.with(|slot| {
        let mut config: Value = serde_json::from_str(slot.borrow().as_ref().unwrap()).unwrap();
        config[0]["canGuaranteeRequestCharge"] = json!(true);
        *slot.borrow_mut() = Some(config.to_string());
    });
    assert!(open(&c).is_err());
    allow_pickup();
    for (confirmed, allowed) in [(false, false), (false, true), (true, false)] {
        assert!(
            c.call(json!({"type":"openIssuer","confirmed":confirmed,"allowPickup":allowed}))
                .is_err()
        );
    }
    for operation in [
        json!({"type":"openIssuer","confirmed":true}),
        json!({"type":"open","confirmed":true,"allowPickup":true}),
        json!({"type":"options","challenge":"alternate"}),
    ] {
        assert!(serde_json::from_value::<Request>(c.action(operation)).is_err());
    }
    assert!(open(&c).is_ok());
}

#[test]
fn r531_only_the_signed_claimant_can_deliver_the_bound_page_once_before_personal_review() {
    let c = prepared();
    let mut snapshot_before = snapshot(&c.owner);
    snapshot_before["audit_log"] = json!(snapshot_before["audit_log"].as_i64().unwrap() + 1);
    assert!(!c.submit(&c.frame()).ok);
    let request = release(&c);
    assert!(!c.submit(&request).ok);
    assert!(!c.submit(&signed_request(&c, &claim(&c))).ok);
    let progress = c.step("status").unwrap();
    let handoff = json!({"status":"issued","pageSha256":digest(&c.page())});
    assert_eq!(progress["pickup"], handoff);
    assert_eq!(progress["status"], "listening");
    assert_eq!(snapshot(&c.owner), snapshot_before);
    c.ready();
    let view = c.step("review").unwrap();
    assert_eq!(view["pickup"], handoff);
    assert_eq!(snapshot(&c.owner), snapshot_before);
    let saved = c.apply(&view, true).unwrap();
    assert_eq!(saved["pickup"], handoff);
    assert_eq!(saved["next"]["sequence"], "1");
    assert!(!c.submit(&request).ok);
    assert_eq!(snapshot(&c.owner)["status"]["settledNano"], "70");
}

#[test]
fn r531_automatic_pickup_cannot_consume_ordinary_inbox_authority_or_expose_the_ledger() {
    let mut c = prepared();
    c.step("stop").unwrap();
    c.lease = c.call(json!({"type":"open","confirmed":true})).unwrap();
    let denied = c.submit(&signed_request(&c, &claim(&c)));
    assert!(!denied.ok);
    let raw = serde_json::to_string(&denied).unwrap();
    for hidden in [
        "verified-a",
        "test-issuer",
        "challenge",
        "pageSha256",
        "previousSha256",
        "generation-a",
        "issuedAtMs",
    ] {
        assert!(!raw.contains(hidden));
    }
    assert!(c.step("status").unwrap().get("pickup").is_none());
    c.ready();
    assert!(c.step("review").unwrap().get("pickup").is_none());
}

#[test]
fn r531_matching_alias_does_not_replace_the_actual_credential_and_native_login() {
    let c = prepared();
    for (key, field) in [
        ("account", json!("verified-b")),
        ("provider", json!("codex")),
        ("issuer", json!("another")),
        ("instance", json!("old-instance")),
        ("proofId", json!("different-proof")),
        ("generation", json!(4)),
        ("keyId", json!("other-key")),
    ] {
        let mut body = claim(&c);
        body["identity"][key] = field;
        assert!(!c.submit(&signed_request(&c, &body)).ok);
    }
    release(&c);
    c.owner
        .with_store(|s| {
            // The signed identity stays immutable while the live native session
            // rolls over. The earlier pickup can no longer deliver a page.
            let edit = s.conn.execute(
                "UPDATE billing_identities SET native_session_ref='retired' WHERE dispatch_id=?1",
                [&c.id],
            );
            assert!(
                edit.unwrap_err()
                    .to_string()
                    .contains("immutable billing identity")
            );
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE sessions SET native_session_ref='replacement' WHERE dispatch_id=?1",
                        [&c.id],
                    )
                    .unwrap(),
                1
            );
            Ok(())
        })
        .unwrap();
    assert!(!c.submit(&c.frame()).ok);
    assert!(c.step("status").is_err());
}

#[test]
fn r531_release_is_bound_to_the_freshest_page_checkpoint_exact_audience_and_request() {
    let c = prepared();
    for (key, value) in [
        ("requestId", json!("other")),
        ("profileGeneration", json!("other")),
        ("sequence", json!(2)),
        ("previousSha256", json!("b".repeat(64))),
        ("pageSha256", json!("A".repeat(64))),
        ("pageSha256", json!("0".repeat(64))),
        ("issuedAtMs", json!(1)),
        ("issuedAtMs", json!(now_ms() + 10000)),
        ("command", json!("budget.status")),
    ] {
        let mut body = claim(&c);
        body[key] = value;
        assert!(!c.submit(&signed_request(&c, &body)).ok);
    }
    let body = claim(&c);
    let request = signed_request(&c, &body);
    for pointer in [
        "/handshake/instanceId",
        "/handshake/capabilities/0",
        "/handshake/capabilities/1",
        "/statementPickup/requestId",
    ] {
        let mut forged = request.clone();
        *forged.pointer_mut(pointer).unwrap() = json!("other");
        assert!(!c.submit(&forged).ok);
    }
    for domain in [
        DOMAIN,
        trust::PAGE_DOMAIN,
        trust::INVOICE_DOMAIN,
        trust::IDENTITY_DOMAIN,
    ] {
        let mut wrong = request.clone();
        wrong["handshake"]["leaseToken"] = json!(c.f.sign(domain, &body));
        assert!(!c.submit(&wrong).ok);
    }
    for extra in [
        "statementDelivery",
        "request",
        "receiptQuery",
        "proof",
        "receiptVerifier",
    ] {
        let mut mixed = request.clone();
        mixed[extra] = json!({});
        assert!(!valid_cli_frame(&mixed));
        assert!(!c.submit(&mixed).ok);
    }
    assert!(!handle_ipc_envelope(&c.owner, &c.owner.leases, &request, "mobile").ok);
    release(&c);
}

#[test]
fn r531_resigned_equivalent_statements_or_another_login_cannot_take_over_the_code() {
    let c = prepared();
    release(&c);
    let other = c.page().replace('\n', "\r\n");
    let mut forged = c.frame();
    forged["statementDelivery"]["page"] = json!(other);
    forged["handshake"]["leaseToken"] = json!(c.f.sign(DOMAIN, &c.proof(&other)));
    assert!(!c.submit(&forged).ok);
    let mut changed = c.proof(&c.page());
    changed["identity"]["instance"] = json!("other");
    let mut forged = c.frame();
    forged["handshake"]["leaseToken"] = json!(c.f.sign(DOMAIN, &changed));
    assert!(!c.submit(&forged).ok);
    c.ready();
}

#[test]
fn r531_a_stopped_or_expired_release_is_inert_after_a_new_opening_or_vault_epoch() {
    let mut c = prepared();
    let first = release(&c);
    let old_page = c.frame();
    c.step("stop").unwrap();
    assert!(!c.submit(&first).ok);
    c.lease = open(&c).unwrap();
    assert!(!c.submit(&old_page).ok);
    c.owner.billing_receiver.elapse();
    assert!(!c.submit(&signed_request(&c, &claim(&c))).ok);
    assert!(c.step("status").is_err());
    c.lease = open(&c).unwrap();
    release(&c);
    let pending = c.frame();
    c.owner.on_vault_locked(now_ms()).unwrap();
    c.owner.on_vault_unlocked();
    assert!(!c.submit(&pending).ok);
    assert!(c.step("review").is_err());
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
}

#[test]
fn r531_a_changed_pin_withdraws_release_even_after_the_page_and_preview_arrived() {
    let c = prepared();
    release(&c);
    c.ready();
    let view = c.step("review").unwrap();
    c.f.pin(false);
    assert!(c.apply(&view, true).is_err());
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
    assert!(c.step("status").is_err());
}

#[test]
fn r531_same_signed_request_id_cannot_reclaim_a_code_after_reopening_or_restart() {
    let mut c = prepared();
    let body = claim(&c);
    let old = signed_request(&c, &body);
    assert!(c.submit(&old).ok);
    c.step("stop").unwrap();
    c.lease = open(&c).unwrap();
    let reused = || {
        let mut newer = claim(&c);
        newer["requestId"] = body["requestId"].clone();
        signed_request(&c, &newer)
    };
    assert!(!c.submit(&reused()).ok);
    drop(c.owner);
    c.owner =
        Arc::new(OrchestrationService::open_persistent(c.dir.path(), "generation-a").unwrap());
    c.lease = open(&c).unwrap();
    let mut fresh = claim(&c);
    fresh["requestId"] = body["requestId"].clone();
    assert!(!c.submit(&signed_request(&c, &fresh)).ok);
    let operation = c
        .owner
        .with_store(|s| {
            Ok(s.conn
                .query_row(
                    "SELECT operation_id FROM audit_log WHERE policy='billing.pickup.v1'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .unwrap())
        })
        .unwrap();
    assert_eq!(operation.len(), 64);
    assert!(!operation.contains(body["requestId"].as_str().unwrap()));
    release(&c);
}

#[test]
fn r531_audit_failure_cannot_publish_an_unrecorded_challenge_or_discard_the_window() {
    let c = prepared();
    let before = snapshot(&c.owner);
    c.owner.with_store(|s|{
        s.conn.execute_batch("CREATE TRIGGER deny_pickup BEFORE INSERT ON audit_log WHEN NEW.policy='billing.pickup.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
        Ok(())
    }).unwrap();
    let proof = signed_request(&c, &claim(&c));
    assert!(!c.submit(&proof).ok);
    assert_eq!(snapshot(&c.owner), before);
    assert_eq!(
        c.step("status").unwrap()["pickup"],
        json!({"status":"waiting"})
    );
    assert!(!c.submit(&c.frame()).ok);
    c.owner
        .with_store(|s| {
            s.conn.execute_batch("DROP TRIGGER deny_pickup").unwrap();
            Ok(())
        })
        .unwrap();
    assert!(c.submit(&proof).ok);
}
