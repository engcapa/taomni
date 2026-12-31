//! Two independent local signing keys. Exercise the production publication
//! and reload paths without any network, credentials or installed trust.
use super::*;

const NEXT_SOURCE: &str = "https://next.example.invalid/prices";

fn successor() -> SigningKey {
    SigningKey::from_bytes(&[53; 32])
}

fn pin(config: &Value) {
    TEST_PIN.with(|slot| *slot.borrow_mut() = Some(config.to_string()));
}

fn successor_body(model: &str, at: i64, seq: u32, price: u64, endpoint: &str) -> Vec<u8> {
    let mut next = catalog(model, at, seq);
    next["issuer"] = json!("successor");
    next["keyId"] = json!("second");
    next["endpoint"] = json!(endpoint);
    next["rates"][0]["pricingVersion"] = json!(format!("signed:successor:{seq}"));
    next["rates"][0]["responsesByService"][0]["inputNanoPerToken"] = json!(price);
    let payload = next.to_string();
    let signature = successor().sign(&[DOMAIN, payload.as_bytes()].concat());
    serde_json::to_vec(&json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}))
        .unwrap()
}

impl TestCatalog {
    pub(in crate::orchestration) fn transfer(&self, at: i64, last: u32, first: u32) -> Value {
        let Fixture(original) = &self.0;
        let config = json!({
            "previous": {"issuer":"fixture","endpoint":SOURCE,"keyId":"fixture-1",
                "publicKeyHex":hex::encode(original.verifying_key().as_bytes()),
                "minimumSequence":1,"revoked":false},
            "next": {"issuer":"successor","endpoint":NEXT_SOURCE,"keyId":"second",
                "publicKeyHex":hex::encode(successor().verifying_key().as_bytes()),
                "minimumSequence":1,"revoked":false},
            "previousLastSequence":last,"nextFirstSequence":first,"switchAtMs":at
        });
        pin(&config);
        config
    }

    pub(in crate::orchestration) fn successor_price(
        &self,
        s: &mut OrchestrationStore,
        model: &str,
        at: i64,
        seq: u32,
        price: u64,
    ) -> i64 {
        let raw = successor_body(model, at, seq, price, NEXT_SOURCE);
        s.publish_price_response(NEXT_SOURCE, &raw, at).unwrap();
        s.latest_pricing_snapshot().window_id.unwrap()
    }
}

#[test]
fn r1596_release_pins_are_complete_distinct_and_cannot_be_supplied_by_a_feed() {
    let f = TestCatalog::new();
    let policy = f.transfer(500, 18, 1);
    let original = authority_version();
    assert!(handover_matches(("fixture", 18), ("successor", 1)));
    assert!(!handover_matches(("successor", 1), ("fixture", 18)));
    for (path, value) in [
        ("/previous/keyId", json!("")),
        ("/next/issuer", json!("fixture")),
        (
            "/next/publicKeyHex",
            json!(
                policy["previous"]["publicKeyHex"]
                    .as_str()
                    .unwrap()
                    .to_uppercase()
            ),
        ),
        ("/previous/endpoint", json!("http://example.invalid/")),
        (
            "/next/endpoint",
            json!("https://bad.example.invalid/?key=secret"),
        ),
        ("/next/revoked", json!(1)),
        ("/next/minimumSequence", json!(0)),
        ("/switchAtMs", json!(0)),
        ("/switchAtMs", json!(9_007_199_254_740_992_i64)),
        ("/previousLastSequence", json!(-1)),
        ("/nextFirstSequence", json!("1")),
        ("/nextFirstSequence", Value::Null),
        ("/previous", Value::Null),
    ] {
        let mut changed = policy.clone();
        *changed.pointer_mut(path).unwrap() = value;
        pin(&changed);
        assert_ne!(original, authority_version());
        assert!(authority().is_err(), "{path}");
    }
    let mut changed = policy.clone();
    changed["next"]["other"] = Value::Null;
    pin(&changed);
    assert!(authority().is_err());
    pin(&policy);
    let mut db = OrchestrationStore::open_in_memory("feed").unwrap();
    let mut injected = catalog("model", 100, 18);
    injected["previous"] = policy["previous"].clone();
    assert!(
        db.publish_price_response(SOURCE, &sign(&f.0, injected), 100)
            .is_err()
    );
    assert_eq!(authority_version(), original);
}

#[test]
fn r1596_publication_fences_endpoints_sequences_and_a_shared_route_at_the_exact_cutover() {
    let f = TestCatalog::new();
    let mut db = OrchestrationStore::open_in_memory("cutover").unwrap();
    let mut transfer = f.transfer(200, 18, 2);
    let old = sign(&f.0, catalog("model", 100, 18));
    let next = successor_body("model", 100, 2, 3, NEXT_SOURCE);
    let unsigned =
        serde_json::to_vec(&crate::orchestration::pricing_table::default_pricing_rates()).unwrap();
    assert!(
        db.publish_price_response(NEXT_SOURCE, &unsigned, 199)
            .is_err()
    );
    assert!(db.publish_price_response(NEXT_SOURCE, &next, 199).is_err());
    assert!(
        db.publish_price_response(SOURCE, &sign(&f.0, catalog("model", 100, 19)), 199)
            .is_err()
    );
    db.publish_price_response(SOURCE, &old, 199).unwrap();
    let before = db.latest_pricing_snapshot();
    assert!(before.is_verified() && before.valid_at(199));
    assert!(!before.valid_at(200));
    assert!(db.publish_price_response(SOURCE, &old, 200).is_err());
    assert!(
        db.publish_price_response(
            NEXT_SOURCE,
            &successor_body("model", 100, 1, 3, NEXT_SOURCE),
            200
        )
        .is_err()
    );
    assert_eq!(db.latest_pricing_snapshot().window_id, before.window_id);
    db.publish_price_response(NEXT_SOURCE, &next, 200).unwrap();
    let new = db.latest_pricing_snapshot();
    assert!(new.is_verified() && new.valid_at(200) && !new.valid_at(199));
    assert!(db.publish_price_response(SOURCE, &old, 199).is_err());
    assert_eq!(db.latest_pricing_snapshot().window_id, new.window_id);

    transfer["next"]["endpoint"] = json!(SOURCE);
    pin(&transfer);
    let mut shared = OrchestrationStore::open_in_memory("same-route").unwrap();
    let next = successor_body("model", 100, 2, 3, SOURCE);
    assert!(shared.publish_price_response(SOURCE, &next, 199).is_err());
    shared.publish_price_response(SOURCE, &old, 199).unwrap();
    assert!(shared.publish_price_response(SOURCE, &old, 200).is_err());
    shared.publish_price_response(SOURCE, &next, 200).unwrap();
    assert_eq!(
        shared.latest_pricing_snapshot().version,
        "signed:successor:2"
    );
}

#[test]
fn r1597_reopen_caps_old_windows_and_independently_rechecks_revocation_and_floors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("handover.sqlite");
    let f = TestCatalog::new();
    let mut db = OrchestrationStore::open(&path, "g").unwrap();
    let old = f.publish(&mut db, "model", 100, 18);
    assert!(db.latest_pricing_snapshot().valid_at(500));
    let policy = f.transfer(500, 18, 1);
    let new = f.successor_price(&mut db, "model", 500, 1, 3);
    drop(db);
    let db = OrchestrationStore::open(&path, "g").unwrap();
    let price = |id, version, at| {
        db.pricing_snapshot_for_observation(version, Some(id))?
            .reference_rate_at("model", at)?
            .response_nano(counts(1))
    };
    let prior = || price(old, "signed:fixture:18", 499);
    let later = || price(new, "signed:successor:1", 500);
    assert_eq!((prior(), later()), (Some(168), Some(334)));
    assert_eq!(price(old, "signed:fixture:18", 500), None);
    for side in ["previous", "next"] {
        let mut revoked = policy.clone();
        revoked[side]["revoked"] = json!(true);
        pin(&revoked);
        assert_eq!(prior().is_some(), side != "previous");
        assert_eq!(later().is_some(), side != "next");
        assert!(!handover_matches(("fixture", 18), ("successor", 1)));
    }
    let mut raised = policy;
    raised["next"]["minimumSequence"] = json!(2);
    pin(&raised);
    assert_eq!((prior(), later()), (Some(168), None));
    assert!(!handover_matches(("fixture", 18), ("successor", 1)));
}
