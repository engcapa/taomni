//! Previously observed intervals belong to the original signed bytes and
//! the locally witnessed window, not to a later deployment's schedule.
use super::*;

const NEXT: &str = "https://later.example.invalid/prices";

fn policy(f: &Fixture, switch: i64) -> Value {
    json!({
        "previous":{"issuer":"fixture","endpoint":SOURCE,"keyId":"fixture-1",
            "publicKeyHex":hex::encode(f.0.verifying_key().as_bytes()),
            "minimumSequence":1,"revoked":false},
        "next":{"issuer":"next","endpoint":NEXT,"keyId":"next-1",
            "publicKeyHex":hex::encode(SigningKey::from_bytes(&[91;32]).verifying_key().as_bytes()),
            "minimumSequence":1,"revoked":false},
        "switchAtMs":switch, "previousLastSequence":3,"nextFirstSequence":1
    })
}

fn pin(value: &Value) {
    TEST_PIN.with(|slot| *slot.borrow_mut() = Some(value.to_string()));
}

fn successor(f: &Fixture) -> Vec<u8> {
    carrier(json!([{"issuer":"fixture","sequence":2,
        "envelope":String::from_utf8(f.body(2,20)).unwrap()}]))
}

fn carrier(entries: Value) -> Vec<u8> {
    edition(1, Some(entries))
}

fn edition(sequence: i64, archive: Option<Value>) -> Vec<u8> {
    let mut manifest = json!({
        "issuer":"next","endpoint":NEXT,"keyId":"next-1","sequence":sequence,
        "validFromMs":100,"validUntilMs":600,
        "rates":[{"modelId":"model","pricingVersion":format!("signed:next:{sequence}"),"currency":"USD",
            "inputNanoPerToken":999,"outputNanoPerToken":17}]
    });
    if let Some(entries) = archive {
        manifest["restoreReceipts"] = entries;
    }
    let payload = manifest.to_string();
    let signature = SigningKey::from_bytes(&[91; 32]).sign(&[DOMAIN, payload.as_bytes()].concat());
    json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())})
        .to_string()
        .into_bytes()
}

#[test]
fn r2904_surviving_receipt_replay_binds_the_actual_signed_carrier_and_its_original_commitment() {
    let f = Fixture::new();
    let mut db = OrchestrationStore::open_in_memory("cutover-carrier").unwrap();
    pin(&policy(&f, 350));
    missing(&f, &mut db);
    pin(&policy(&f, 450));
    // This earlier edition is genuine but never carried the archived quote.
    db.publish_price_response(NEXT, &edition(1, None), 500)
        .unwrap();
    let unrelated: String = db.conn.query_row(
        "SELECT operation_id FROM audit_log WHERE policy='usage.pricing.original.v1' AND created_at=500",
        [],|r|r.get(0)).unwrap();
    let raw = edition(
        2,
        Some(json!([{"issuer":"fixture","sequence":2,
        "envelope":String::from_utf8(f.body(2,20)).unwrap()}])),
    );
    db.publish_price_response(NEXT, &raw, 510).unwrap();
    assert_eq!(repaired(&db), 1);
    assert!(verified(&db));
    db.conn.execute_batch("SAVEPOINT changed_carrier").unwrap();
    db.conn
        .execute(
            "UPDATE audit_log SET result=?1 WHERE policy='usage.pricing.restored.v1'",
            [&unrelated],
        )
        .unwrap();
    assert!(db.publish_price_response(NEXT, &raw, 520).is_err());
    assert_eq!(db.latest_pricing_snapshot().window_id, Some(5));
    db.conn
        .execute_batch("ROLLBACK TO changed_carrier; RELEASE changed_carrier")
        .unwrap();

    // A valid-looking digest of the actual carrier is not equivalent to
    // the commitment of its original window/rates/raw envelope.
    db.conn.execute_batch("SAVEPOINT changed_digest").unwrap();
    db.conn
        .execute(
            "UPDATE audit_log SET result=?1 WHERE policy='usage.pricing.original.v1'
        AND created_at=510",
            [&"a".repeat(64)],
        )
        .unwrap();
    assert!(db.publish_price_response(NEXT, &raw, 520).is_err());
    assert_eq!(db.latest_pricing_snapshot().window_id, Some(5));
    db.conn
        .execute_batch("ROLLBACK TO changed_digest; RELEASE changed_digest")
        .unwrap();
    db.publish_price_response(NEXT, &raw, 520).unwrap();
    assert_eq!(db.latest_pricing_snapshot().window_id, Some(6));
    assert_eq!(repaired(&db), 1);
}

fn historical(db: &OrchestrationStore) -> Vec<(i64, i64, i64, String)> {
    let mut query = db
        .conn
        .prepare(
            "SELECT w.id,w.fetched_at_ms,w.stale_after_ms,t.rates_json
         FROM usage_pricing_windows w JOIN usage_pricing_table t USING(pricing_version)
         WHERE w.pricing_version LIKE 'signed:fixture:%' ORDER BY w.id",
        )
        .unwrap();
    query
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn original_audits(db: &OrchestrationStore) -> Vec<(String, String, i64)> {
    let mut query = db
        .conn
        .prepare(
            "SELECT operation_id,result,created_at FROM audit_log
         WHERE policy='usage.pricing.original.v1' AND created_at<=300 ORDER BY created_at",
        )
        .unwrap();
    query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn r2901_original_cutoff_survives_changed_release_schedule_without_extending_a_quote() {
    for (old_cut, new_cut) in [(350, 450), (450, 350)] {
        let f = Fixture::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cutover.sqlite");
        let mut db = OrchestrationStore::open(&path, "cutover").unwrap();
        pin(&policy(&f, old_cut));
        missing(&f, &mut db);
        let history = historical(&db);
        assert_eq!(history[1].2, old_cut);
        let audit = original_audits(&db);
        assert_eq!(audit.len(), 3);
        drop(db);
        let mut db = OrchestrationStore::open(&path, "cutover").unwrap();
        let updated = policy(&f, new_cut);
        pin(&updated);
        let raw = successor(&f);
        // First recover the previously observed interval. Then re-fetch the
        // identical carrier without publishing another recovery audit.
        for now in [500, 510] {
            assert_eq!(
                db.publish_price_response(NEXT, &raw, now).unwrap(),
                ("signed:next:1".into(), 1)
            );
            assert_eq!(repaired(&db), 1);
            assert_eq!(historical(&db), history);
            assert_eq!(original_audits(&db), audit);
            let quote = db
                .pricing_snapshot_for_observation("signed:fixture:2", Some(2))
                .unwrap();
            let end = old_cut.min(new_cut);
            assert!(quote.is_verified());
            assert!(!quote.valid_at(199));
            assert!(quote.valid_at(200));
            assert!(quote.valid_at(end - 1));
            assert!(!quote.valid_at(end));
            assert_eq!(
                db.reference_cost_at(
                    "signed:fixture:2",
                    Some(2),
                    "model",
                    end - 1,
                    [1, 0, 0, 0, 1, 0],
                    Basis::Total
                )
                .and_then(|v| v.amount()),
                Some(37)
            );
            assert!(
                db.reference_cost_at(
                    "signed:fixture:2",
                    Some(2),
                    "model",
                    end,
                    [1, 0, 0, 0, 1, 0],
                    Basis::Total
                )
                .is_none()
            );
            let original: String = db.conn.query_row(
                "SELECT envelope FROM signed_price_receipts WHERE pricing_version='signed:fixture:2'",
                [],|r|r.get(0)).unwrap();
            assert_eq!(original.as_bytes(), f.body(2, 20));
            assert_eq!(db.latest_pricing_snapshot().version, "signed:next:1");
        }
        assert_eq!(db.latest_pricing_snapshot().window_id, Some(5));
        // An ambiguous surviving restore audit cannot attest the distinct
        // cutoff on another refresh, even with the original bytes present.
        for damage in [
            "UPDATE audit_log SET result='elsewhere' WHERE policy='usage.pricing.restored.v1'",
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log
             WHERE policy='usage.pricing.original.v1'
               AND operation_id=(SELECT result FROM audit_log WHERE policy='usage.pricing.restored.v1')",
        ] {
            db.conn.execute_batch("SAVEPOINT corrupt_audit").unwrap();
            db.conn.execute_batch(damage).unwrap();
            assert!(db.publish_price_response(NEXT, &raw, 515).is_err(), "{damage}");
            assert_eq!(db.latest_pricing_snapshot().window_id, Some(5));
            db.conn
                .execute_batch("ROLLBACK TO corrupt_audit; RELEASE corrupt_audit")
                .unwrap();
        }
        // Restoration is intentionally one-shot after subsequent loss.
        db.conn
            .execute_batch(
                "DROP TRIGGER IF EXISTS retain_signed_price_receipts;
                 DELETE FROM signed_price_receipts WHERE pricing_version='signed:fixture:2'",
            )
            .unwrap();
        assert!(db.publish_price_response(NEXT, &raw, 520).is_err());
        assert_eq!(db.latest_pricing_snapshot().window_id, Some(5));
        assert_eq!(repaired(&db), 1);
        assert!(!verified(&db));
        assert_eq!(historical(&db), history);
    }
}

#[test]
fn r2903_changed_cutoff_single_archive_and_atomic_batch_preserve_the_original_witnesses() {
    let f = Fixture::new();
    let mut db = OrchestrationStore::open_in_memory("same-issuer").unwrap();
    let mut original = policy(&f, 350);
    original["previousLastSequence"] = json!(4);
    pin(&original);
    missing(&f, &mut db);
    let prior = historical(&db);
    let mut changed = original;
    changed["switchAtMs"] = json!(450);
    pin(&changed);
    let raw = retransmit(&f);
    db.publish_price_response(SOURCE, &raw, 320).unwrap();
    db.publish_price_response(SOURCE, &raw, 330).unwrap();
    assert_eq!(repaired(&db), 1);
    assert!(verified(&db));
    assert_eq!(historical(&db)[..3], prior);
    assert!(
        !db.pricing_snapshot_for_observation("signed:fixture:2", Some(2))
            .unwrap()
            .valid_at(350)
    );

    // The new narrow recovery must retain the existing all-or-nothing batch
    // contract. A later invalid original rolls back the first recovered one.
    let f = Fixture::new();
    let mut db = OrchestrationStore::open_in_memory("cutover-batch").unwrap();
    pin(&policy(&f, 350));
    missing(&f, &mut db);
    db.conn
        .execute("DELETE FROM signed_price_receipts WHERE sequence=1", [])
        .unwrap();
    let prior = historical(&db);
    let audit = original_audits(&db);
    pin(&policy(&f, 450));
    let bad = carrier(json!([
        {"issuer":"fixture","sequence":1,"envelope":String::from_utf8(f.body(1,10)).unwrap()},
        {"issuer":"fixture","sequence":2,"envelope":String::from_utf8(f.body(2,20)).unwrap()+" "}
    ]));
    assert!(db.publish_price_response(NEXT, &bad, 500).is_err());
    assert_eq!(db.latest_pricing_snapshot().window_id, Some(3));
    assert_eq!(historical(&db), prior);
    assert_eq!(original_audits(&db), audit);
    assert_eq!(repaired(&db), 0);
    let remaining: i64 = db
        .conn
        .query_row("SELECT count(*) FROM signed_price_receipts", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(remaining, 1);
}

#[test]
fn r2902_changed_schedule_never_repairs_an_unwitnessed_or_no_longer_trusted_edition() {
    for damage in [
        "DELETE FROM audit_log WHERE created_at=200",
        "UPDATE audit_log SET result='other' WHERE created_at=200",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE created_at=200",
        "DROP TRIGGER usage_pricing_window_no_update;
         UPDATE usage_pricing_windows SET stale_after_ms=351 WHERE id=2",
    ] {
        let f = Fixture::new();
        let mut db = OrchestrationStore::open_in_memory("cutover").unwrap();
        pin(&policy(&f,350));
        missing(&f,&mut db);
        db.conn.execute_batch(damage).unwrap();
        pin(&policy(&f,450));
        assert!(db.publish_price_response(NEXT,&successor(&f),500).is_err(),"{damage}");
        assert_eq!(repaired(&db),0);
        assert_eq!(db.latest_pricing_snapshot().window_id,Some(3));
        assert!(!verified(&db));
    }
    for (path, value) in [
        ("/previous/revoked", json!(true)),
        ("/previous/minimumSequence", json!(3)),
        ("/previous/keyId", json!("different")),
        ("/previousLastSequence", json!(1)),
        ("/switchAtMs", json!(150)),
    ] {
        let f = Fixture::new();
        let mut db = OrchestrationStore::open_in_memory("cutover-authority").unwrap();
        pin(&policy(&f, 350));
        missing(&f, &mut db);
        let mut updated = policy(&f, 450);
        *updated.pointer_mut(path).unwrap() = value;
        pin(&updated);
        assert!(
            db.publish_price_response(NEXT, &successor(&f), 500)
                .is_err(),
            "{path}"
        );
        assert_eq!(repaired(&db), 0);
        assert_eq!(db.latest_pricing_snapshot().window_id, Some(3));
        assert!(!verified(&db));
    }
}
