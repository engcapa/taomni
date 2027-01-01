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
