//! Exercise the public writer transaction, not a stand-alone JSON decoder.
use super::*;

fn publish(f: &Fixture, sequence: i64, entries: Value, legacy: bool) -> Vec<u8> {
    let mut signed: Value = serde_json::from_slice(&f.body(sequence, 90)).unwrap();
    let mut data: Value = serde_json::from_str(signed["payload"].as_str().unwrap()).unwrap();
    data["restoreReceipts"] = entries;
    if legacy {
        data["restoreReceipt"] = json!({"sequence":1,"envelope":f.original(1)});
    }
    let payload = data.to_string();
    let sig = f.0.sign(&[DOMAIN, payload.as_bytes()].concat());
    signed["payload"] = json!(payload);
    signed["signatureHex"] = json!(hex::encode(sig.to_bytes()));
    serde_json::to_vec(&signed).unwrap()
}

impl Fixture {
    fn original(&self, sequence: i64) -> String {
        String::from_utf8(self.body(sequence, sequence as u64 * 10)).unwrap()
    }

    fn entry(&self, sequence: i64) -> Value {
        json!({"issuer":"fixture","sequence":sequence,"envelope":self.original(sequence)})
    }
}

fn status(db: &OrchestrationStore) -> (i64, i64, i64, i64) {
    db.conn
        .query_row(
            "SELECT (SELECT count(*) FROM signed_price_receipts),
                (SELECT count(*) FROM audit_log WHERE policy='usage.pricing.restored.v1'),
                (SELECT count(*) FROM usage_pricing_windows),
                (SELECT count(*) FROM usage_pricing_table)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
}

fn damaged(f: &Fixture, db: &mut OrchestrationStore, count: i64) {
    for sequence in 1..=count {
        db.publish_price_response(SOURCE, f.original(sequence).as_bytes(), 100 + sequence)
            .unwrap();
    }
    db.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts;
         DELETE FROM signed_price_receipts WHERE sequence<>2;",
        )
        .unwrap();
    assert_eq!(status(db), (1, 0, count, count));
}

#[test]
fn r1806_bounded_archive_reopens_without_replacing_survivors_or_importing_unseen_versions() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("batch.sqlite");
    let mut db = OrchestrationStore::open(&path, "batch").unwrap();
    damaged(&f, &mut db, 31);
    let entries: Vec<_> = (1..=32).map(|n| f.entry(n)).collect();
    let raw = publish(&f, 33, json!(entries), false);
    db.publish_price_response(SOURCE, &raw, 400).unwrap();
    assert_eq!(status(&db), (32, 30, 32, 32));
    drop(db);
    let mut db = OrchestrationStore::open(&path, "batch").unwrap();
    db.publish_price_response(SOURCE, &raw, 410).unwrap();
    assert_eq!(status(&db), (32, 30, 33, 32));
    assert!(
        db.pricing_snapshot_for_version("signed:fixture:32")
            .is_none()
    );
    for sequence in 1..=31 {
        let version = format!("signed:fixture:{sequence}");
        let old = db
            .pricing_snapshot_for_observation(&version, Some(sequence))
            .unwrap();
        assert!(old.is_verified() && old.valid_at(100 + sequence));
        assert!(!old.valid_at(99 + sequence));
        assert_eq!(old.rates[0].input_nano_per_token, sequence as u128 * 10);
    }
    let mut fresh = OrchestrationStore::open_in_memory("empty").unwrap();
    fresh.publish_price_response(SOURCE, &raw, 400).unwrap();
    assert_eq!(status(&fresh), (1, 0, 1, 1));
}

#[test]
fn r1806_reject_mixed_duplicate_ambiguous_and_excessive_archive_fields_on_first_fetch() {
    let f = Fixture::new();
    let mut db = OrchestrationStore::open_in_memory("shape").unwrap();
    let a = f.entry(1);
    let b = f.entry(2);
    let too_many: Vec<_> = (1..=33).map(|n| f.entry(n)).collect();
    for entries in [
        Value::Null,
        json!([]),
        json!({}),
        json!([a, a]),
        json!([b, a]),
        json!([f.entry(34)]),
        json!([f.entry(35)]),
        json!([f.entry(0)]),
        json!([["fixture", 1, f.original(1)]]),
        json!([{"issuer":"fixture","sequence":2,"envelope":""}]),
        json!([{"issuer":"fixture","sequence":2,"envelope":f.original(1)}]),
        json!([{"issuer":"fixture","sequence":2,"envelope":"not an envelope"}]),
        json!([{"issuer":"fixture","sequence":2,"envelope":f.original(2),"endpoint":SOURCE}]),
        json!([{"issuer":"other","sequence":2,"envelope":f.original(2)}]),
        json!([{"sequence":2,"envelope":f.original(2)}]),
        json!([{"issuer":"fixture","sequence":2,"envelope":" ".repeat(MAX_PRICING_BYTES)}]),
        json!(too_many),
    ] {
        assert!(
            db.publish_price_response(SOURCE, &publish(&f, 34, entries, false), 400)
                .is_err()
        );
        assert_eq!(status(&db), (0, 0, 0, 0));
    }
    assert!(
        db.publish_price_response(SOURCE, &publish(&f, 34, json!([a]), true), 400)
            .is_err()
    );
    assert_eq!(status(&db), (0, 0, 0, 0));
}

#[test]
fn r1807_a_late_conflict_or_failed_write_rolls_back_all_recoveries_and_the_new_price() {
    let f = Fixture::new();
    let entries = json!([f.entry(1), f.entry(2), f.entry(3)]);
    let raw = publish(&f, 4, entries.clone(), false);
    for damage in [
        "DELETE FROM audit_log WHERE created_at=103",
        "DROP TRIGGER usage_pricing_window_no_delete; DELETE FROM usage_pricing_windows WHERE id=2",
        "DROP TRIGGER usage_pricing_window_no_delete; DROP TRIGGER usage_pricing_version_no_delete;
         DELETE FROM usage_pricing_windows WHERE id=1; DELETE FROM usage_pricing_table WHERE fetched_at_ms=101",
        "CREATE TRIGGER reject_third BEFORE INSERT ON signed_price_receipts WHEN NEW.sequence=3
         BEGIN SELECT RAISE(ABORT,'third'); END",
        "CREATE TRIGGER reject_second_audit BEFORE INSERT ON audit_log WHEN NEW.decision='restored'
         AND EXISTS(SELECT 1 FROM audit_log WHERE decision='restored') BEGIN SELECT RAISE(IGNORE); END",
        "CREATE TRIGGER reject_current BEFORE INSERT ON signed_price_receipts WHEN NEW.sequence=4
         BEGIN SELECT RAISE(ABORT,'publication'); END",
    ] {
        let mut db = OrchestrationStore::open_in_memory("abort").unwrap();
        damaged(&f, &mut db, 3);
        db.conn.execute_batch(damage).unwrap();
        let before = status(&db);
        assert!(db.publish_price_response(SOURCE, &raw, 400).is_err(), "{damage}");
        assert!(db.conn.is_autocommit());
        assert_eq!(status(&db), before);
        assert_eq!(db.latest_pricing_snapshot().window_id, Some(3));
    }
    let mut db = OrchestrationStore::open_in_memory("late").unwrap();
    damaged(&f, &mut db, 3);
    for index in [1, 2] {
        let mut bad = entries.clone();
        bad[index]["envelope"] = json!(f.original(index as i64 + 1) + " ");
        assert!(
            db.publish_price_response(SOURCE, &publish(&f, 4, bad, false), 400)
                .is_err()
        );
        assert_eq!(status(&db), (1, 0, 3, 3));
        assert_eq!(db.latest_pricing_snapshot().window_id, Some(3));
    }
    db.publish_price_response(SOURCE, &raw, 400).unwrap();
    assert_eq!(status(&db), (4, 2, 4, 4));
    db.conn
        .execute("DELETE FROM signed_price_receipts WHERE sequence=3", [])
        .unwrap();
    assert!(db.publish_price_response(SOURCE, &raw, 410).is_err());
    assert_eq!(status(&db), (3, 2, 4, 4));
}

#[test]
fn r1807_a_relayed_edition_is_never_instructions_to_recover_its_own_enclosures() {
    let f = Fixture::new();
    let mut db = OrchestrationStore::open_in_memory("nested").unwrap();
    db.publish_price_response(SOURCE, &f.body(1, 10), 110)
        .unwrap();
    let relay = publish(&f, 2, json!([f.entry(1)]), false);
    db.publish_price_response(SOURCE, &relay, 120).unwrap();
    db.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts; DELETE FROM signed_price_receipts;",
        )
        .unwrap();
    let second =
        json!({"issuer":"fixture","sequence":2,"envelope":String::from_utf8(relay).unwrap()});
    db.publish_price_response(SOURCE, &publish(&f, 3, json!([second]), false), 140)
        .unwrap();
    assert_eq!(status(&db), (2, 1, 3, 3));
    let verified = |id| {
        db.pricing_snapshot_for_observation(&format!("signed:fixture:{id}"), Some(id))
            .unwrap()
            .is_verified()
    };
    assert!(!verified(1));
    assert!(verified(2) && verified(3));
}
