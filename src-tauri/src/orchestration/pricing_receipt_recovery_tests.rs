//! Original local observations and later retransmission by the test issuer.
use super::*;

fn recovery(f: &Fixture, replacement: Value) -> Vec<u8> {
    let mut body: Value = serde_json::from_slice(&f.body(4, 1000)).unwrap();
    let mut payload: Value = serde_json::from_str(body["payload"].as_str().unwrap()).unwrap();
    payload["restoreReceipt"] = replacement;
    let payload = payload.to_string();
    let sig = f.0.sign(&[DOMAIN, payload.as_bytes()].concat());
    body["payload"] = json!(payload);
    body["signatureHex"] = json!(hex::encode(sig.to_bytes()));
    serde_json::to_vec(&body).unwrap()
}

fn retransmit(f: &Fixture) -> Vec<u8> {
    recovery(
        f,
        json!({"sequence":2,"envelope":String::from_utf8(f.body(2, 20)).unwrap()}),
    )
}

fn missing(f: &Fixture, s: &mut OrchestrationStore) {
    for sequence in 1..=3 {
        s.publish_price_response(
            SOURCE,
            &f.body(sequence, sequence as u64 * 10),
            sequence * 100,
        )
        .unwrap();
    }
    // Simulate an incomplete restore. Normal deletes are prohibited.
    s.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts;
         DELETE FROM signed_price_receipts WHERE sequence=2;",
        )
        .unwrap();
    assert!(!verified(s));
}

fn verified(s: &OrchestrationStore) -> bool {
    s.pricing_snapshot_for_observation("signed:fixture:2", Some(2))
        .is_some_and(|p| p.is_verified())
}

fn repaired(s: &OrchestrationStore) -> i64 {
    s.conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE policy='usage.pricing.restored.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn r1776_a_reissued_original_survives_reopen_and_cannot_refresh_an_old_window() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("receipt.sqlite");
    let mut s = OrchestrationStore::open(&db, "restore").unwrap();
    missing(&f, &mut s);
    drop(s);
    let mut s = OrchestrationStore::open(&db, "restore").unwrap();
    let current = retransmit(&f);
    for now in [400, 410] {
        assert_eq!(
            s.publish_price_response(SOURCE, &current, now).unwrap(),
            ("signed:fixture:4".into(), 1)
        );
        assert_eq!(repaired(&s), 1);
        assert!(verified(&s));
    }
    drop(s);
    let s = OrchestrationStore::open(&db, "restore").unwrap();
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(5));
    assert_eq!(s.latest_pricing_snapshot().version, "signed:fixture:4");
    let previous = s
        .pricing_snapshot_for_observation("signed:fixture:2", Some(2))
        .unwrap();
    assert!(previous.is_verified());
    assert!(!previous.valid_at(199));
    assert!(previous.valid_at(200));
    assert!(!previous.valid_at(600));
    assert_eq!(
        s.reference_cost_at(
            "signed:fixture:2",
            Some(2),
            "model",
            201,
            [1, 0, 0, 0, 1, 0],
            Basis::Total
        )
        .and_then(|v| v.amount()),
        Some(37)
    );
    f.pin(3, false);
    assert!(!verified(&s));
    assert!(s.latest_pricing_snapshot().is_verified());
}

#[test]
fn r1777_a_missing_or_changed_original_cannot_be_recreated_from_the_rate_or_the_new_feed() {
    for damage in [
        "DELETE FROM audit_log WHERE created_at=200",
        "UPDATE audit_log SET result='other' WHERE created_at=200",
        "UPDATE audit_log SET actor='other' WHERE created_at=200",
        "UPDATE audit_log SET created_at=201 WHERE created_at=200",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE created_at=200",
        "DROP TRIGGER usage_pricing_version_no_update;
         UPDATE usage_pricing_table SET rates_json=rates_json||' ' WHERE fetched_at_ms=200",
        "DROP TRIGGER usage_pricing_window_no_update;
         UPDATE usage_pricing_windows SET stale_after_ms=599 WHERE id=2",
        "DROP TRIGGER usage_pricing_window_no_delete;
         DELETE FROM usage_pricing_windows WHERE id=2",
    ] {
        let f=Fixture::new();
        let mut s=OrchestrationStore::open_in_memory("invalid").unwrap();
        missing(&f,&mut s);
        s.conn.execute_batch(damage).unwrap();
        assert!(s.publish_price_response(SOURCE,&retransmit(&f),400).is_err(), "{damage}");
        assert_eq!(repaired(&s),0);
        assert!(!verified(&s));
        assert_eq!(s.latest_pricing_snapshot().window_id,Some(3));
    }
}

#[test]
fn r1777_only_the_signed_exact_bytes_from_a_still_trusted_older_edition_qualify() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("reissue").unwrap();
    missing(&f, &mut s);
    let exact = String::from_utf8(f.body(2, 20)).unwrap();
    for altered in [
        Value::Null,
        json!({"sequence":4,"envelope":exact}),
        json!({"sequence":2,"envelope":exact,"pin":"injected"}),
        json!({"sequence":2,"envelope":format!("{exact} ")}),
        json!({"sequence":2,"envelope":String::from_utf8(f.body(2,21)).unwrap()}),
        json!({"sequence":2,"envelope":String::from_utf8(f.body(1,10)).unwrap()}),
    ] {
        assert!(
            s.publish_price_response(SOURCE, &recovery(&f, altered), 400)
                .is_err()
        );
        assert!(!verified(&s));
    }
    f.pin(3, false); // today's feed is valid, but not the older receipt
    assert!(
        s.publish_price_response(SOURCE, &retransmit(&f), 400)
            .is_err()
    );
    f.pin(1, false);
    assert_eq!(repaired(&s), 0);
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(3));
    s.publish_price_response(SOURCE, &retransmit(&f), 400)
        .unwrap();
    s.conn
        .execute("DELETE FROM signed_price_receipts WHERE sequence=2", [])
        .unwrap();
    assert!(
        s.publish_price_response(SOURCE, &retransmit(&f), 410)
            .is_err()
    );
    assert_eq!(repaired(&s), 1);
    assert!(!verified(&s));
}

#[test]
fn r1778_recovery_and_the_new_price_commit_or_roll_back_as_one_refresh() {
    for trigger in [
        "CREATE TRIGGER reject_restore BEFORE INSERT ON audit_log WHEN NEW.decision='restored'
         BEGIN SELECT RAISE(ABORT,'restore'); END;",
        "CREATE TRIGGER ignore_original BEFORE INSERT ON audit_log WHEN NEW.decision='verified'
         BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER reject_current BEFORE INSERT ON signed_price_receipts WHEN NEW.sequence=4
         BEGIN SELECT RAISE(ABORT,'latest'); END;",
    ] {
        let f = Fixture::new();
        let mut s = OrchestrationStore::open_in_memory("rollback").unwrap();
        missing(&f, &mut s);
        s.conn.execute_batch(trigger).unwrap();
        assert!(
            s.publish_price_response(SOURCE, &retransmit(&f), 400)
                .is_err()
        );
        assert_eq!(repaired(&s), 0);
        assert!(!verified(&s));
        assert_eq!(s.latest_pricing_snapshot().window_id, Some(3));
    }
}

#[test]
fn r1778_no_import_into_a_fresh_profile_or_unsigned_downgrade_on_a_broken_pointer() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fresh").unwrap();
    s.publish_price_response(SOURCE, &retransmit(&f), 400)
        .unwrap();
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(1));
    assert_eq!(repaired(&s), 0);
    assert!(s.pricing_snapshot_for_version("signed:fixture:2").is_none());
    s.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts; DELETE FROM signed_price_receipts;",
        )
        .unwrap();
    assert!(
        s.publish_price_response(SOURCE, &f.body(3, 90), 410)
            .is_err()
    );
    let unsigned =
        serde_json::to_vec(&super::super::super::pricing_table::default_pricing_rates()).unwrap();
    assert!(
        s.publish_price_response("https://other.invalid/", &unsigned, 410)
            .is_err()
    );
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(1));
    assert!(!s.latest_pricing_snapshot().is_verified());
}
