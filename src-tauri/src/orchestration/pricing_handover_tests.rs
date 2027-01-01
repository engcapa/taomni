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

fn scheduled_key(name: &str) -> SigningKey {
    SigningKey::from_bytes(
        &[match name {
            "third" => 71,
            "fourth" => 73,
            _ => panic!("test issuer"),
        }; 32],
    )
}

impl TestCatalog {
    pub(in crate::orchestration) fn schedule(&self) -> Value {
        let first = self.transfer(200, 18, 1);
        let extra = |name: &str| {
            json!({
                "issuer":name,"keyId":name,"endpoint":SOURCE,"minimumSequence":1,"revoked":false,
                "publicKeyHex":hex::encode(scheduled_key(name).verifying_key().as_bytes())
            })
        };
        let schedule = json!({
            "issuers":[first["previous"],first["next"],extra("third"),extra("fourth")],
            "changes":[
                {"switchAtMs":200,"previousLastSequence":18,"nextFirstSequence":1},
                {"switchAtMs":250,"previousLastSequence":1,"nextFirstSequence":7},
                {"switchAtMs":300,"previousLastSequence":7,"nextFirstSequence":5}
            ]
        });
        pin(&schedule);
        schedule
    }

    pub(in crate::orchestration) fn apply_schedule(&self, settings: &Value) {
        pin(settings);
    }

    pub(in crate::orchestration) fn publish_batch(
        &self,
        db: &mut OrchestrationStore,
        entries: Value,
    ) -> Result<(String, usize), OrchestrationError> {
        let mut body = catalog("model", 400, 6);
        body["issuer"] = json!("fourth");
        body["keyId"] = json!("fourth");
        body["rates"][0]["pricingVersion"] = json!("signed:fourth:6");
        body["restoreReceipts"] = entries;
        let payload = body.to_string();
        let signature = scheduled_key("fourth").sign(&[DOMAIN, payload.as_bytes()].concat());
        let raw = serde_json::to_vec(
            &json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}),
        )
        .unwrap();
        db.publish_price_response(SOURCE, &raw, 400)
    }

    pub(in crate::orchestration) fn scheduled_price(
        &self,
        s: &mut OrchestrationStore,
        name: &str,
        at: i64,
        seq: u32,
        price: u64,
    ) -> Option<i64> {
        let mut body = catalog("model", at, seq);
        body["issuer"] = json!(name);
        body["keyId"] = json!(name);
        body["rates"][0]["pricingVersion"] = json!(format!("signed:{name}:{seq}"));
        body["rates"][0]["responsesByService"][0]["inputNanoPerToken"] = json!(price);
        let payload = body.to_string();
        let signature = scheduled_key(name).sign(&[DOMAIN, payload.as_bytes()].concat());
        let raw = serde_json::to_vec(
            &json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}),
        )
        .unwrap();
        s.publish_price_response(SOURCE, &raw, at).ok()?;
        s.latest_pricing_snapshot().window_id
    }
}

#[test]
fn r1636_a_release_requires_unique_issuers_and_exact_ordered_boundaries() {
    let f = TestCatalog::new();
    let policy = f.schedule();
    assert!(handover_matches(("fixture", 18), ("successor", 1)));
    assert!(handover_matches(("successor", 1), ("third", 7)));
    assert!(handover_matches(("third", 7), ("fourth", 5)));
    assert!(!handover_matches(("fixture", 18), ("third", 7)));
    assert!(!handover_matches(("third", 7), ("successor", 1)));
    let mut short = policy.clone();
    for count in (1..=3).rev() {
        short["issuers"].as_array_mut().unwrap().truncate(count);
        short["changes"].as_array_mut().unwrap().truncate(count - 1);
        pin(&short);
        assert_eq!(authority().is_ok(), count == 3);
    }
    for (path, value) in [
        ("/issuers/3/issuer", json!("fixture")),
        (
            "/issuers/2/publicKeyHex",
            json!(
                policy["issuers"][0]["publicKeyHex"]
                    .as_str()
                    .unwrap()
                    .to_uppercase()
            ),
        ),
        ("/changes/2/switchAtMs", json!(250)),
        ("/changes/2/previousLastSequence", json!(6)),
        ("/changes/1/switchAtMs", json!(199)),
        ("/changes/1/nextFirstSequence", json!(0)),
        ("/changes/2/nextFirstSequence", json!("5")),
        ("/changes", json!([])),
        ("/issuers/2", Value::Null),
    ] {
        let mut altered = policy.clone();
        *altered.pointer_mut(path).unwrap() = value;
        pin(&altered);
        assert!(authority().is_err(), "{path}");
    }
    let mut altered = policy.clone();
    altered["changes"][1]["endpoint"] = json!(NEXT_SOURCE);
    pin(&altered);
    assert!(authority().is_err());
}

#[test]
fn r1637_each_middle_price_has_an_exact_issuer_counter_and_exclusive_end() {
    let f = TestCatalog::new();
    let policy = f.schedule();
    let mut db = OrchestrationStore::open_in_memory("cutovers").unwrap();
    f.publish(&mut db, "model", 100, 18);
    f.successor_price(&mut db, "model", 200, 1, 2);
    assert!(
        db.publish_price_response(
            NEXT_SOURCE,
            &successor_body("model", 230, 2, 4, NEXT_SOURCE),
            230
        )
        .is_err()
    );
    for (at, seq) in [(249, 7), (250, 6), (250, 8), (300, 7)] {
        assert_eq!(f.scheduled_price(&mut db, "third", at, seq, 3), None);
    }
    let third = f.scheduled_price(&mut db, "third", 250, 7, 3).unwrap();
    assert_eq!(f.scheduled_price(&mut db, "fourth", 300, 4, 4), None);
    let fourth = f.scheduled_price(&mut db, "fourth", 300, 5, 4).unwrap();
    let price = |id, version, at| {
        db.pricing_snapshot_for_observation(version, Some(id))?
            .reference_rate_at("model", at)?
            .response_nano(counts(1))
    };
    assert_eq!(price(third, "signed:third:7", 299), Some(334));
    assert_eq!(price(third, "signed:third:7", 300), None);
    let mut raised = policy;
    raised["issuers"][3]["minimumSequence"] = json!(6);
    pin(&raised);
    assert_eq!(price(fourth, "signed:fourth:5", 300), None);
    assert_eq!(price(third, "signed:third:7", 299), Some(334));
    assert!(!handover_matches(("third", 7), ("fourth", 5)));
}

#[test]
fn r1809_identical_sequence_numbers_cannot_exchange_receipts_across_namespaces() {
    let source = TestCatalog::new();
    source.transfer(200, 1, 1);
    let mut db = OrchestrationStore::open_in_memory("same-number").unwrap();
    let old = sign(&source.0, catalog("model", 100, 1));
    let new = successor_body("model", 200, 1, 3, NEXT_SOURCE);
    db.publish_price_response(SOURCE, &old, 100).unwrap();
    db.publish_price_response(NEXT_SOURCE, &new, 200).unwrap();
    db.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts; DELETE FROM signed_price_receipts;",
        )
        .unwrap();
    let reissue = |left: &[u8], right: &[u8]| {
        let mut data = catalog("model", 300, 2);
        data["issuer"] = json!("successor");
        data["keyId"] = json!("second");
        data["endpoint"] = json!(NEXT_SOURCE);
        data["rates"][0]["pricingVersion"] = json!("signed:successor:2");
        data["restoreReceipts"] = json!([
            {"issuer":"fixture","sequence":1,"envelope":std::str::from_utf8(left).unwrap()},
            {"issuer":"successor","sequence":1,"envelope":std::str::from_utf8(right).unwrap()}
        ]);
        let payload = data.to_string();
        let sig = successor().sign(&[DOMAIN, payload.as_bytes()].concat());
        serde_json::to_vec(&json!({"payload":payload,"signatureHex":hex::encode(sig.to_bytes())}))
            .unwrap()
    };
    assert!(
        db.publish_price_response(NEXT_SOURCE, &reissue(&new, &old), 300)
            .is_err()
    );
    assert!(!db.latest_pricing_snapshot().is_verified());
    db.publish_price_response(NEXT_SOURCE, &reissue(&old, &new), 300)
        .unwrap();
    for (id, issuer, amount) in [(1, "fixture", 168), (2, "successor", 334)] {
        let snapshot = db
            .pricing_snapshot_for_observation(&format!("signed:{issuer}:1"), Some(id))
            .unwrap();
        assert_eq!(
            snapshot
                .reference_rate_at("model", 100 * id)
                .unwrap()
                .response_nano(counts(1)),
            Some(amount)
        );
    }
}
