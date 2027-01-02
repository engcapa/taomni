use super::*;
use crate::orchestration::pricing_authority::tests::responses::TestCatalog;
use crate::orchestration::pricing_journal::{MAX_WINDOWS, bounded_refreshes};

fn request(key: &str, version: u32, at: i64) -> Request {
    Request {
        key: key.into(),
        pinned_at_dispatch: false,
        version: format!("signed:fixture:{version}"),
        model: "model".into(),
        sent: at,
        received: at + 1,
        observed: at + 2,
        counts: ResponseCounts {
            tier: 1,
            ordinary: 83,
            cached: 10,
            writes: 7,
            lifetimes: Some((3, 4)),
            output: 11,
        },
    }
}

fn tables() -> (TestCatalog, OrchestrationStore, i64, i64) {
    let source = TestCatalog::new();
    let mut db = OrchestrationStore::open_in_memory("windows").unwrap();
    let first = source.publish(&mut db, "model", 100, 1);
    let second = source.publish_changed(&mut db, "model", 200, 2, 2);
    (source, db, first, second)
}

fn pair(first: i64, second: i64) -> Windows {
    // Deliberately opposite to record order and lexical key order.
    Windows(BTreeMap::from([
        (second, vec![request("a", 2, 200)]),
        (first, vec![request("z", 1, 197)]),
    ]))
}

#[test]
fn r1526_use_each_original_signed_rate_in_order_even_when_the_older_one_has_not_expired() {
    let (source, mut db, a, b) = tables();
    let mut rows = pair(a, b);
    rows.0.get_mut(&a).unwrap().push(request("first", 1, 100));
    source.publish_changed(&mut db, "model", 300, 3, 999);
    let quote = rows.finish(&db, 3).unwrap();
    assert_eq!(quote.observed_through, 202);
    assert_eq!(quote.amounts["z"], 168);
    assert_eq!(quote.amounts["a"], 251);
    let mut view = json!({});
    quote.project(&mut view);
    assert_eq!(
        view,
        json!({"referenceNanoUsd":"587","referenceWindows":[
        {"requests":2,"referenceNanoUsd":"336"},{"requests":1,"referenceNanoUsd":"251"}]})
    );
    assert!(!view.to_string().contains("fixture"));
    assert!(!view.to_string().contains("first"));
}

#[test]
fn r1526_every_timestamp_and_version_must_belong_to_exactly_its_recorded_window() {
    let (_source, db, a, b) = tables();
    for kind in 0..10 {
        let mut rows = pair(a, b);
        let old = &mut rows.0.get_mut(&a).unwrap()[0];
        match kind {
            0 => old.observed = 200,
            1 => old.received = 200,
            2 => old.sent = 99,
            3 => old.version = "signed:fixture:2".into(),
            4 => old.model = "Model".into(),
            5 => old.counts.tier = 7,
            6 => rows.0.get_mut(&b).unwrap()[0].observed = 600200,
            7 => rows.0.get_mut(&b).unwrap()[0].sent = 199,
            8 => rows.0.get_mut(&b).unwrap()[0].key = "z".into(),
            9 => rows.0.get_mut(&b).unwrap()[0].version = "signed:fixture:1".into(),
            _ => unreachable!(),
        }
        assert!(rows.finish(&db, 2).is_none(), "case {kind}");
    }
}

#[test]
fn r1526_missing_intervening_editions_and_revoked_receipts_cannot_support_a_subtotal() {
    let (source, mut db, a, b) = tables();
    let c = source.publish_changed(&mut db, "model", 300, 3, 3);
    let mut skipped = pair(a, b);
    skipped.0.remove(&b);
    skipped.0.insert(c, vec![request("third", 3, 300)]);
    assert!(skipped.finish(&db, 2).is_none());
    let mut complete = pair(a, b);
    complete.0.insert(c, vec![request("third", 3, 300)]);
    assert_eq!(complete.finish(&db, 3).unwrap().nano, 168 + 251 + 334);
    assert!(pair(a, b).finish(&db, 3).is_none());
    source.revoke();
    assert!(pair(a, b).finish(&db, 2).is_none());
}

#[test]
fn r1526_same_catalog_can_refresh_without_merging_windows_and_a_single_window_keeps_its_shape() {
    let source = TestCatalog::new();
    let mut db = OrchestrationStore::open_in_memory("refresh").unwrap();
    let a = source.publish(&mut db, "model", 100, 1);
    let version = "signed:fixture:1";
    let b = source.refresh(&mut db, version, 200);
    assert_ne!(a, b);
    let mut rows = pair(a, b);
    rows.0.get_mut(&b).unwrap()[0].version = version.into();
    let quote = rows.finish(&db, 2).unwrap();
    assert_eq!(quote.nano, 336);
    assert_eq!(quote.parts.len(), 2);
    let one = Windows(BTreeMap::from([(a, vec![request("only", 1, 120)])]));
    let mut view = json!({});
    one.finish(&db, 1).unwrap().project(&mut view);
    assert_eq!(view, json!({"referenceNanoUsd":"168"}));
}

#[test]
fn r1526_bounded_window_count_and_missing_evidence_never_yield_an_empty_quote() {
    let (_source, db, a, b) = tables();
    assert!(Windows::default().finish(&db, 0).is_none());
    let mut many = pair(a, b);
    for i in 0..15 {
        many.0
            .get_mut(&b)
            .unwrap()
            .push(request(&i.to_string(), 2, 220));
    }
    assert!(many.finish(&db, 17).is_none());
    let mut rows = pair(a, b);
    rows.0.get_mut(&b).unwrap().push(request("third", 1, 231));
    assert!(rows.finish(&db, 3).is_none());
}

fn separated(first: i64, last: i64) -> Windows {
    let mut rows = Windows(BTreeMap::from([
        (first, vec![request("first", 1, 197)]),
        (last, vec![request("third", 3, 300)]),
    ]));
    for entry in rows.0.values_mut().flatten() {
        entry.pinned_at_dispatch = true;
    }
    rows
}

#[test]
fn r1546_original_pins_bridge_only_proven_unused_refreshes_without_charging_them() {
    let (source, mut db, first, _) = tables();
    source.refresh(&mut db, "signed:fixture:2", 250);
    let last = source.publish_changed(&mut db, "model", 300, 3, 3);
    let quote = separated(first, last).finish(&db, 2).unwrap();
    assert_eq!(quote.amounts.len(), 2);
    assert_eq!(quote.amounts["first"], 168);
    assert_eq!(quote.amounts["third"], 334);
    let mut view = json!({});
    quote.project(&mut view);
    assert_eq!(
        view,
        json!({"referenceNanoUsd":"502","referenceWindows":[
            {"requests":1,"referenceNanoUsd":"168"},
            {"requests":1,"referenceNanoUsd":"334","afterUnusedRefresh":true}
        ]})
    );
    for window in [first, last] {
        let mut rows = separated(first, last);
        rows.0.get_mut(&window).unwrap()[0].pinned_at_dispatch = false;
        assert!(rows.finish(&db, 2).is_none());
    }
    for field in ["received", "observed"] {
        let mut rows = separated(first, last);
        let old = &mut rows.0.get_mut(&first).unwrap()[0];
        if field == "received" {
            old.received = 200;
        } else {
            old.observed = 200;
        }
        assert!(rows.finish(&db, 2).is_none());
    }
    source.revoke();
    assert!(separated(first, last).finish(&db, 2).is_none());
}

#[test]
fn r1547_reject_ambiguous_unsigned_and_missing_intervening_refreshes() {
    for damage in ["missing", "unsigned", "overlap", "backwards", "unverified"] {
        let (source, mut db, first, unused) = tables();
        let last = source.publish_changed(&mut db, "model", 300, 3, 3);
        // Corrupt an isolated copy without changing either priced endpoint.
        db.conn
            .execute_batch(
                "DROP TRIGGER usage_pricing_window_no_update;
            DROP TRIGGER usage_pricing_window_no_delete;",
            )
            .unwrap();
        match damage {
            "missing" => db
                .conn
                .execute("DELETE FROM usage_pricing_windows WHERE id=?1", [unused])
                .unwrap(),
            "unsigned" => {
                db.conn.execute_batch("INSERT INTO usage_pricing_table(pricing_version,fetched_at_ms,stale_after_ms,rates_json)
                    VALUES('local:unused',200,99999,'[]')").unwrap();
                db.conn.execute("UPDATE usage_pricing_windows SET pricing_version='local:unused' WHERE id=?1",[unused]).unwrap()
            }
            "overlap" => db
                .conn
                .execute(
                    "UPDATE usage_pricing_windows SET fetched_at_ms=300 WHERE id=?1",
                    [unused],
                )
                .unwrap(),
            "backwards" => db
                .conn
                .execute(
                    "UPDATE usage_pricing_windows SET fetched_at_ms=99 WHERE id=?1",
                    [unused],
                )
                .unwrap(),
            "unverified" => db
                .conn
                .execute(
                    "UPDATE usage_pricing_windows SET stale_after_ms=200 WHERE id=?1",
                    [unused],
                )
                .unwrap(),
            _ => unreachable!(),
        };
        assert!(separated(first, last).finish(&db, 2).is_none(), "{damage}");
    }
}

#[test]
fn r1547_limit_includes_unused_windows_and_does_not_truncate_to_endpoints() {
    let (source, mut db, first, _) = tables();
    for offset in 1..MAX_WINDOWS - 1 {
        source.refresh(&mut db, "signed:fixture:2", 200 + offset);
    }
    let last = source.publish_changed(&mut db, "model", 300, 3, 3);
    assert_eq!(last - first, MAX_WINDOWS);
    assert!(separated(first, last).finish(&db, 2).is_none());
}

fn across(old: i64, new: i64) -> Windows {
    let mut left = request("earlier", 18, 197);
    left.pinned_at_dispatch = true;
    let mut right = request("later", 1, 300);
    right.version = "signed:successor:1".into();
    right.pinned_at_dispatch = true;
    Windows(BTreeMap::from([(old, vec![left]), (new, vec![right])]))
}

#[test]
fn r1598_two_pinned_requests_can_cross_only_the_reviewed_issuer_boundary() {
    let source = TestCatalog::new();
    let mut db = OrchestrationStore::open_in_memory("change").unwrap();
    let first = source.publish(&mut db, "model", 100, 18);
    source.transfer(200, 18, 1);
    let last = source.successor_price(&mut db, "model", 300, 1, 3);
    let quote = across(first, last).finish(&db, 2).unwrap();
    assert_eq!(quote.amounts["earlier"], 168);
    assert_eq!(quote.amounts["later"], 334);
    let mut view = json!({});
    quote.project(&mut view);
    assert_eq!(
        view,
        json!({"referenceNanoUsd":"502","referenceWindows":[
            {"requests":1,"referenceNanoUsd":"168"},
            {"requests":1,"referenceNanoUsd":"334","afterIssuerChange":true}
        ]})
    );
    for id in [first, last] {
        let mut legacy = across(first, last);
        legacy.0.get_mut(&id).unwrap()[0].pinned_at_dispatch = false;
        assert!(legacy.finish(&db, 2).is_none());
    }
    for field in ["observed", "received"] {
        let mut crossing = across(first, last);
        let old = &mut crossing.0.get_mut(&first).unwrap()[0];
        if field == "received" {
            old.received = 200;
        } else {
            old.observed = 200;
        }
        assert!(crossing.finish(&db, 2).is_none());
    }
    // A later signed edition cannot fill a missing boundary version,
    // even if both used windows still verify independently.
    source.transfer(200, 19, 1);
    assert!(
        db.pricing_snapshot_for_observation("signed:fixture:18", Some(first))
            .unwrap()
            .is_verified()
    );
    assert!(db.latest_pricing_snapshot().is_verified());
    assert!(across(first, last).finish(&db, 2).is_none());
    source.transfer(200, 18, 1);
    let later = source.successor_price(&mut db, "model", 400, 2, 3);
    let mut direct = across(first, later);
    direct.0.get_mut(&later).unwrap()[0].version = "signed:successor:2".into();
    let second = &mut direct.0.get_mut(&later).unwrap()[0];
    second.sent = 400;
    second.received = 401;
    second.observed = 402;
    db.conn
        .execute_batch("DROP TRIGGER usage_pricing_window_no_delete;")
        .unwrap();
    db.conn
        .execute("DELETE FROM usage_pricing_windows WHERE id=?1", [last])
        .unwrap();
    assert!(direct.finish(&db, 2).is_none());
}

#[test]
fn r1598_unused_boundary_editions_contribute_one_transition_and_no_cost() {
    let source = TestCatalog::new();
    let mut db = OrchestrationStore::open_in_memory("intermediate").unwrap();
    let first = source.publish(&mut db, "model", 100, 18);
    source.transfer(250, 19, 1);
    source.publish_changed(&mut db, "model", 200, 19, 999);
    source.successor_price(&mut db, "model", 250, 1, 777);
    let last = source.successor_price(&mut db, "model", 300, 2, 3);
    let rows = || {
        let mut group = across(first, last);
        group.0.get_mut(&last).unwrap()[0].version = "signed:successor:2".into();
        group
    };
    let mut view = json!({});
    rows().finish(&db, 2).unwrap().project(&mut view);
    assert_eq!(
        view,
        json!({"referenceNanoUsd":"502","referenceWindows":[
            {"requests":1,"referenceNanoUsd":"168"},
            {"requests":1,"referenceNanoUsd":"334","afterUnusedRefresh":true,"afterIssuerChange":true}
        ]})
    );
    source.transfer(250, 19, 2);
    assert!(rows().finish(&db, 2).is_none());
    source.transfer(250, 19, 1);
    assert_eq!(rows().finish(&db, 2).unwrap().nano, 502);
    source.revoke();
    assert!(rows().finish(&db, 2).is_none());
}

fn scheduled_turn(include_middle: bool, [a, b, c, d]: [i64; 4]) -> Windows {
    let mut result = across(a, d);
    result.0.get_mut(&d).unwrap()[0].version = "signed:fourth:5".into();
    if include_middle {
        for (id, key, version, at) in [
            (b, "middle", "signed:successor:1", 200),
            (c, "other", "signed:third:7", 250),
        ] {
            let mut observed = request(key, 1, at);
            observed.version = version.into();
            observed.pinned_at_dispatch = true;
            result.0.insert(id, vec![observed]);
        }
    }
    result
}

fn editions(source: &TestCatalog, db: &mut OrchestrationStore) -> [i64; 4] {
    [
        source.publish(db, "model", 100, 18),
        source.successor_price(db, "model", 200, 1, 2),
        source.scheduled_price(db, "third", 250, 7, 3).unwrap(),
        source.scheduled_price(db, "fourth", 300, 5, 4).unwrap(),
    ]
}

#[test]
fn r1638_all_transfers_are_counted_once_without_pricing_unused_receipts() {
    let source = TestCatalog::new();
    source.schedule();
    let mut db = OrchestrationStore::open_in_memory("schedule").unwrap();
    let ids = editions(&source, &mut db);
    let mut page = json!({});
    scheduled_turn(true, ids)
        .finish(&db, 4)
        .unwrap()
        .project(&mut page);
    assert_eq!(
        page,
        json!({"referenceNanoUsd":"1170","referenceWindows":[
            {"requests":1,"referenceNanoUsd":"168"},
            {"requests":1,"referenceNanoUsd":"251","issuerChanges":1},
            {"requests":1,"referenceNanoUsd":"334","issuerChanges":1},
            {"requests":1,"referenceNanoUsd":"417","issuerChanges":1}
        ]})
    );
    scheduled_turn(false, ids)
        .finish(&db, 2)
        .unwrap()
        .project(&mut page);
    assert_eq!(
        page,
        json!({"referenceNanoUsd":"585","referenceWindows":[
            {"requests":1,"referenceNanoUsd":"168"},
            {"requests":1,"referenceNanoUsd":"417","afterUnusedRefresh":true,"issuerChanges":3}
        ]})
    );
    let mut mixed = scheduled_turn(true, ids);
    mixed.0.remove(&ids[1]);
    mixed.finish(&db, 3).unwrap().project(&mut page);
    assert_eq!(page["referenceWindows"][1]["issuerChanges"], 2);
    assert_eq!(page["referenceWindows"][2]["issuerChanges"], 1);
    assert_eq!(page["referenceNanoUsd"], "919");
}

#[test]
fn r1639_reopening_cannot_skip_a_revoked_changed_or_missing_middle_authority() {
    let source = TestCatalog::new();
    let config = source.schedule();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("rates.sqlite");
    let mut db = OrchestrationStore::open(&path, "schedule").unwrap();
    let ids = editions(&source, &mut db);
    drop(db);
    let db = OrchestrationStore::open(&path, "schedule").unwrap();
    let quote = || scheduled_turn(false, ids).finish(&db, 2);
    assert_eq!(quote().unwrap().nano, 585);
    for middle in [1, 2] {
        let mut revoked = config.clone();
        revoked["issuers"][middle]["revoked"] = json!(true);
        source.apply_schedule(&revoked);
        assert!(quote().is_none());
    }
    let mut changed = config.clone();
    changed["changes"][1]["previousLastSequence"] = json!(2);
    source.apply_schedule(&changed);
    assert!(quote().is_none());
    source.apply_schedule(&config);
    for id in ids {
        let mut turn = scheduled_turn(true, ids);
        turn.0.get_mut(&id).unwrap()[0].pinned_at_dispatch = false;
        assert!(turn.finish(&db, 4).is_none());
    }
    assert_eq!(quote().unwrap().nano, 585);
    let erase = || {
        db.conn
            .execute("DELETE FROM usage_pricing_windows WHERE id=?1", [ids[1]])
    };
    // Normal writes cannot cause this failure. First prove that the
    // reopened store protects the original. Simulate damage only inside
    // a savepoint on this disposable database and restore both objects.
    assert_eq!(
        erase().unwrap_err().sqlite_error_code(),
        Some(rusqlite::ErrorCode::ConstraintViolation)
    );
    assert_eq!(quote().unwrap().nano, 585);
    db.conn
        .execute_batch(
            "SAVEPOINT missing_middle;
             DROP TRIGGER usage_pricing_window_no_delete;",
        )
        .unwrap();
    assert_eq!(erase().unwrap(), 1);
    assert!(quote().is_none());
    db.conn
        .execute_batch("ROLLBACK TO missing_middle; RELEASE missing_middle;")
        .unwrap();
    assert_eq!(quote().unwrap().nano, 585);
    assert_eq!(
        erase().unwrap_err().sqlite_error_code(),
        Some(rusqlite::ErrorCode::ConstraintViolation)
    );
}

#[path = "response_long_window_tests.rs"]
mod extended;
