use super::*;
use crate::orchestration::pricing_authority::tests::responses::TestCatalog;

fn request(key: &str, version: u32, at: i64) -> Request {
    Request {
        key: key.into(),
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
