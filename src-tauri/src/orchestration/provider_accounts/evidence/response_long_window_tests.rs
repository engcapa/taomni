//! Real in-memory journal and local test issuer. No endpoint is contacted.
use super::*;

fn repeated(n: i64) -> (TestCatalog, OrchestrationStore, i64, i64) {
    let (issuer, mut db, first, _) = tables();
    for offset in 1..=n - 3 {
        issuer.refresh(&mut db, "signed:fixture:2", 200 + offset);
    }
    let last = issuer.publish_changed(&mut db, "model", 300, 3, 3);
    assert_eq!(last - first + 1, n);
    (issuer, db, first, last)
}

#[test]
fn r1736_long_refresh_journals_require_all_original_pins_without_charging_unused_editions() {
    for n in [33, 64] {
        let (issuer, db, first, last) = repeated(n);
        let quote = separated(first, last).finish(&db, 2).unwrap();
        assert_eq!(quote.nano, 502);
        let mut view = json!({});
        quote.project(&mut view);
        assert_eq!(
            view,
            json!({"referenceNanoUsd":"502","referenceWindows":[
                {"requests":1,"referenceNanoUsd":"168"},
                {"requests":1,"referenceNanoUsd":"334","afterUnusedRefresh":true}
            ]})
        );
        for id in [first, last] {
            let mut no_pin = separated(first, last);
            no_pin.0.get_mut(&id).unwrap()[0].pinned_at_dispatch = false;
            assert!(no_pin.finish(&db, 2).is_none());
        }
        issuer.revoke();
        assert!(separated(first, last).finish(&db, 2).is_none());
    }
    let (_issuer, db, first, last) = repeated(65);
    assert!(separated(first, last).finish(&db, 2).is_none());
}

#[test]
fn r1737_a_long_refresh_cannot_hide_an_invalid_middle_window_behind_a_valid_size_check() {
    let (_issuer, db, first, last) = repeated(64);
    let middle = first + 36;
    // Recreate a damaged historical store in a reversible test transaction.
    db.conn
        .execute_batch(
            "SAVEPOINT damaged;
        DROP TRIGGER usage_pricing_window_no_update;
        DROP TRIGGER usage_pricing_window_no_delete;",
        )
        .unwrap();
    assert_eq!(
        db.conn
            .execute(
                "UPDATE usage_pricing_windows SET stale_after_ms=fetched_at_ms WHERE id=?1",
                [middle]
            )
            .unwrap(),
        1
    );
    assert!(bounded_refreshes(&db, first, last));
    assert!(separated(first, last).finish(&db, 2).is_none());
    assert_eq!(
        db.conn
            .execute("DELETE FROM usage_pricing_windows WHERE id=?1", [middle])
            .unwrap(),
        1
    );
    assert!(!bounded_refreshes(&db, first, last));
    assert!(separated(first, last).finish(&db, 2).is_none());
    db.conn
        .execute_batch("ROLLBACK TO damaged; RELEASE damaged;")
        .unwrap();
    assert_eq!(separated(first, last).finish(&db, 2).unwrap().nano, 502);
}

#[test]
fn r1737_full_edition_count_stays_bounded_for_small_signed_originals() {
    for editions in [32, 33] {
        let (issuer, mut db, first, _) = tables();
        for version in 3..editions {
            issuer.publish_changed(&mut db, "model", 200 + i64::from(version), version, 3);
        }
        if editions == 32 {
            issuer.refresh(&mut db, "signed:fixture:31", 250);
        }
        let last = issuer.publish_changed(&mut db, "model", 300, editions, 3);
        assert_eq!(last - first + 1, 33);
        let mut rows = separated(first, last);
        rows.0.get_mut(&last).unwrap()[0].version = format!("signed:fixture:{editions}");
        assert_eq!(
            rows.finish(&db, 2).map(|q| q.nano),
            (editions == 32).then_some(502)
        );
    }
}

#[test]
fn r1738_long_journals_charge_bytes_per_refresh_but_do_not_restrict_the_original_32() {
    for windows in [32, 33] {
        let issuer = TestCatalog::new();
        let mut db = OrchestrationStore::open_in_memory("long-repeated-body").unwrap();
        let first = issuer.publish(&mut db, "model", 100, 1);
        issuer.publish_padded(&mut db, 200);
        for offset in 1..=windows - 3 {
            issuer.refresh(&mut db, "signed:fixture:2", 200 + offset);
        }
        let last = issuer.publish_changed(&mut db, "model", 300, 3, 3);
        assert_eq!(last - first + 1, windows);
        assert!(!bounded_refreshes(&db, first, last));
        assert_eq!(
            separated(first, last).finish(&db, 2).map(|q| q.nano),
            (windows == 32).then_some(502)
        );
    }
}

#[test]
fn r1779_a_recovered_middle_receipt_does_not_price_refreshes_or_replace_a_dispatch_pin() {
    for n in [3, 64] {
        let (issuer, mut db, first, last) = repeated(n);
        let raw: String = db
            .conn
            .query_row(
                "SELECT envelope FROM signed_price_receipts WHERE sequence=2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        db.conn
            .execute_batch(
                "DROP TRIGGER retain_signed_price_receipts;
             DELETE FROM signed_price_receipts WHERE sequence=2;",
            )
            .unwrap();
        assert!(separated(first, last).finish(&db, 2).is_none());
        issuer.retransmit_second(&mut db, &raw);
        let quote = separated(first, last).finish(&db, 2).unwrap();
        assert_eq!(quote.amounts.len(), 2);
        assert_eq!(quote.amounts["first"], 168);
        assert_eq!(quote.amounts["third"], 334);
        assert_eq!(quote.nano, 502);
        let mut no_pin = separated(first, last);
        no_pin.0.get_mut(&first).unwrap()[0].pinned_at_dispatch = false;
        assert!(no_pin.finish(&db, 2).is_none());
        issuer.revoke();
        assert!(separated(first, last).finish(&db, 2).is_none());
    }
}

fn take_archive(db: &OrchestrationStore) -> Value {
    let entries: Vec<Value> = db
        .conn
        .prepare(
            "SELECT r.issuer,r.sequence,r.envelope FROM signed_price_receipts r
         JOIN usage_pricing_table t ON t.pricing_version=r.pricing_version
         ORDER BY t.fetched_at_ms",
        )
        .unwrap()
        .query_map([], |row| {
            Ok(json!({
                "issuer":row.get::<_, String>(0)?,
                "sequence":row.get::<_, i64>(1)?,
                "envelope":row.get::<_, String>(2)?
            }))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(entries.len(), 4);
    db.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts; DELETE FROM signed_price_receipts;",
        )
        .unwrap();
    json!(entries)
}

#[test]
fn r1808_recovery_respects_all_three_transfers_without_repricing_or_recreating_dispatch_pins() {
    let source = TestCatalog::new();
    let config = source.schedule();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retransmit.sqlite");
    let mut db = OrchestrationStore::open(&path, "transfers").unwrap();
    let ids = editions(&source, &mut db);
    let entries = take_archive(&db);
    assert!(scheduled_turn(false, ids).finish(&db, 2).is_none());
    assert_eq!(
        source.publish_batch(&mut db, entries).unwrap(),
        ("signed:fourth:6".into(), 1)
    );
    drop(db);
    let db = OrchestrationStore::open(&path, "transfers").unwrap();
    assert_eq!(db.latest_pricing_snapshot().window_id, Some(5));
    assert_eq!(scheduled_turn(true, ids).finish(&db, 4).unwrap().nano, 1170);
    let mut page = json!({});
    scheduled_turn(false, ids)
        .finish(&db, 2)
        .unwrap()
        .project(&mut page);
    assert_eq!(page["referenceNanoUsd"], "585");
    assert_eq!(page["referenceWindows"][1]["issuerChanges"], 3);
    assert_eq!(page["referenceWindows"][1]["afterUnusedRefresh"], true);
    let mut legacy = scheduled_turn(false, ids);
    legacy.0.get_mut(&ids[3]).unwrap()[0].pinned_at_dispatch = false;
    assert!(legacy.finish(&db, 2).is_none());
    let mut revoked = config;
    revoked["issuers"][2]["revoked"] = json!(true);
    source.apply_schedule(&revoked);
    assert!(scheduled_turn(false, ids).finish(&db, 2).is_none());
    assert!(db.latest_pricing_snapshot().is_verified());
}

#[test]
fn r1809_a_relay_cannot_change_order_identity_original_endpoint_or_intermediate_trust() {
    let source = TestCatalog::new();
    let config = source.schedule();
    let mut db = OrchestrationStore::open_in_memory("reject-relay").unwrap();
    let ids = editions(&source, &mut db);
    let entries = take_archive(&db);
    let check = |db: &mut OrchestrationStore, batch: Value| {
        assert!(source.publish_batch(db, batch).is_err());
        let count: i64 = db
            .conn
            .query_row(
                "SELECT (SELECT count(*) FROM signed_price_receipts)
                    + (SELECT count(*) FROM audit_log WHERE policy='usage.pricing.restored.v1')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
        assert_eq!(db.latest_pricing_snapshot().window_id, Some(ids[3]));
    };
    for bad in [
        json!([entries[2], entries[0]]),
        json!([entries[0], entries[1], entries[1]]),
        json!([entries[0],{"issuer":"successor","sequence":1,"envelope":entries[2]["envelope"]}]),
        json!([entries[0],{"issuer":"fourth","sequence":6,"envelope":entries[3]["envelope"]}]),
        json!([entries[0],{"issuer":"third","sequence":6,"envelope":entries[2]["envelope"]}]),
    ] {
        check(&mut db, bad);
    }
    for (path, value) in [
        (
            "/issuers/1/endpoint",
            json!("https://other.example.invalid/"),
        ),
        ("/issuers/1/publicKeyHex", json!("2f".repeat(32))),
        ("/issuers/2/revoked", json!(true)),
        ("/changes/1/switchAtMs", json!(249)),
        ("/changes/2/nextFirstSequence", json!(6)),
    ] {
        let mut altered = config.clone();
        *altered.pointer_mut(path).unwrap() = value;
        source.apply_schedule(&altered);
        check(&mut db, entries.clone());
    }
    let mut blocked = config.clone();
    blocked["issuers"][1]["revoked"] = json!(true);
    source.apply_schedule(&blocked);
    check(&mut db, json!([entries[0]]));
    source.apply_schedule(&config);
    source.publish_batch(&mut db, entries).unwrap();
    assert_eq!(scheduled_turn(false, ids).finish(&db, 2).unwrap().nano, 585);
}

#[test]
fn r1810_restoring_a_pretransfer_price_retains_the_earlier_release_cutoff() {
    let source = TestCatalog::new();
    let mut db = OrchestrationStore::open_in_memory("before-schedule").unwrap();
    let first = source.publish(&mut db, "model", 100, 18);
    assert!(db.latest_pricing_snapshot().valid_at(500));
    source.schedule();
    let second = source.successor_price(&mut db, "model", 200, 1, 2);
    let third = source.scheduled_price(&mut db, "third", 250, 7, 3).unwrap();
    let fourth = source
        .scheduled_price(&mut db, "fourth", 300, 5, 4)
        .unwrap();
    let entries = take_archive(&db);
    source.publish_batch(&mut db, entries).unwrap();
    let original = db
        .pricing_snapshot_for_observation("signed:fixture:18", Some(first))
        .unwrap();
    assert!(original.is_verified() && original.valid_at(199));
    assert!(!original.valid_at(200));
    assert_eq!(
        scheduled_turn(false, [first, second, third, fourth])
            .finish(&db, 2)
            .unwrap()
            .nano,
        585
    );
}
