//! Schedules below are test vectors, not provider prices.
use super::*;
use crate::orchestration::{
    pricing_table::ReferenceCost,
    usage::{ResponseCounts, TokenUsage, calculate_cost},
};

fn catalog(model: &str, at: i64, seq: u32) -> Value {
    json!({
        "issuer":"fixture","keyId":"fixture-1","endpoint":SOURCE,
        "sequence":seq,"validFromMs":at,"validUntilMs":at+600_000,
        "cacheWritePricing":"perLifetime","responsesPricing":"perService",
        "rates":[{"modelId":model,"pricingVersion":format!("signed:fixture:{seq}"),
            "currency":"USD","inputNanoPerToken":555,"outputNanoPerToken":666,
            "responsesByService":[
                {"serviceTier":"default","inputNanoPerToken":1,"cacheReadNanoPerToken":2,
                 "cacheWriteNanoPerToken":3,"outputNanoPerToken":4},
                {"serviceTier":"flex","inputNanoPerToken":11,"cacheReadNanoPerToken":3,
                 "cacheWriteByLifetime":{"thirtyMinuteNanoPerToken":13,"twelveHourNanoPerToken":19},
                 "outputNanoPerToken":23},
                {"serviceTier":"priority","inputNanoPerToken":7,"cacheReadNanoPerToken":0,
                 "cacheWriteNanoPerToken":0,"outputNanoPerToken":0}
            ]
        }]
    })
}

fn sign(f: &Fixture, value: Value) -> Vec<u8> {
    let payload = value.to_string();
    let signature = f.0.sign(&[DOMAIN, payload.as_bytes()].concat());
    serde_json::to_vec(&json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}))
        .unwrap()
}

pub(in crate::orchestration) struct TestCatalog(Fixture);
impl TestCatalog {
    pub(in crate::orchestration) fn new() -> Self {
        Self(Fixture::new())
    }

    pub(in crate::orchestration) fn publish(
        &self,
        s: &mut OrchestrationStore,
        model: &str,
        at: i64,
        seq: u32,
    ) -> i64 {
        s.publish_price_response(SOURCE, &sign(&self.0, catalog(model, at, seq)), at)
            .unwrap();
        s.latest_pricing_snapshot().window_id.unwrap()
    }

    // Whitespace outside the signed payload counts toward the byte
    // budget each time the original envelope is rechecked.
    pub(in crate::orchestration) fn publish_padded(
        &self,
        s: &mut OrchestrationStore,
        at: i64,
    ) -> i64 {
        let mut original = sign(&self.0, catalog("model", at, 2));
        original.resize(144 * 1024, b' ');
        s.publish_price_response(SOURCE, &original, at).unwrap();
        s.latest_pricing_snapshot().window_id.unwrap()
    }

    pub(in crate::orchestration) fn publish_changed(
        &self,
        s: &mut OrchestrationStore,
        model: &str,
        at: i64,
        seq: u32,
        input_nano: u64,
    ) -> i64 {
        let mut next = catalog(model, at, seq);
        next["rates"][0]["responsesByService"][0]["inputNanoPerToken"] = json!(input_nano);
        s.publish_price_response(SOURCE, &sign(&self.0, next), at)
            .unwrap();
        s.latest_pricing_snapshot().window_id.unwrap()
    }

    pub(in crate::orchestration) fn refresh(
        &self,
        s: &mut OrchestrationStore,
        version: &str,
        at: i64,
    ) -> i64 {
        let raw: String = s
            .conn
            .query_row(
                "SELECT envelope FROM signed_price_receipts WHERE pricing_version=?1",
                [version],
                |row| row.get(0),
            )
            .unwrap();
        s.publish_price_response(SOURCE, raw.as_bytes(), at)
            .unwrap();
        s.latest_pricing_snapshot().window_id.unwrap()
    }

    pub(in crate::orchestration) fn retransmit_second(
        &self,
        s: &mut OrchestrationStore,
        old: &str,
    ) {
        let mut next = catalog("model", 400, 4);
        next["restoreReceipt"] = json!({"sequence":2, "envelope":old});
        s.publish_price_response(SOURCE, &sign(&self.0, next), 400)
            .unwrap();
    }

    pub(in crate::orchestration) fn revoke(&self) {
        self.0.pin(1, true);
    }
}

fn rates() -> (TestCatalog, OrchestrationStore) {
    let f = TestCatalog::new();
    let mut store = OrchestrationStore::open_in_memory("fixture").unwrap();
    f.publish(&mut store, "model", 100, 1);
    (f, store)
}

fn counts(tier: u32) -> ResponseCounts {
    ResponseCounts {
        tier,
        ordinary: 83,
        cached: 10,
        output: 11,
        writes: 7,
        lifetimes: Some((3, 4)),
    }
}

#[test]
fn r1491_signed_responses_require_a_declared_service_and_complete_exclusive_rates() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
    for bad in [
        "missing",
        "empty",
        "null",
        "no-schedule",
        "mode",
        "null-mode",
        "duplicate",
        "auto",
        "future",
        "hybrid",
        "short",
        "conflict",
        "null-flat",
        "limit",
        "unknown",
        "no-write",
        "missing-lifetime",
        "lifetime-base",
        "missing-read",
        "foreign",
    ] {
        let mut body = catalog("model", 100, 1);
        let mut model = body["rates"][0].take();
        let schedule = &mut model["responsesByService"];
        match bad {
            "missing" => {
                body.as_object_mut().unwrap().remove("responsesPricing");
            }
            "null-mode" => body["responsesPricing"] = Value::Null,
            "mode" => body["responsesPricing"] = json!("perTier"),
            "missing-lifetime" => {
                body.as_object_mut().unwrap().remove("cacheWritePricing");
            }
            "empty" => *schedule = json!([]),
            "null" => *schedule = Value::Null,
            "no-schedule" => {
                model.as_object_mut().unwrap().remove("responsesByService");
            }
            "duplicate" => schedule[0]["serviceTier"] = json!("flex"),
            "auto" | "future" => schedule[0]["serviceTier"] = json!(bad),
            "hybrid" => {
                body["messagesPricing"] = json!("perService");
                model["messagesByService"] = json!([
                {"serviceTier":"standard","speed":"standard","inputNanoPerToken":1,
                 "cacheReadNanoPerToken":1,"cacheWriteNanoPerToken":1,"outputNanoPerToken":1}]);
            }
            "short" => {
                schedule[1]["cacheWriteByLifetime"]
                    .as_object_mut()
                    .unwrap()
                    .remove("twelveHourNanoPerToken");
            }
            "conflict" => schedule[1]["cacheWriteNanoPerToken"] = json!(1),
            "null-flat" => schedule[1]["cacheWriteNanoPerToken"] = Value::Null,
            "limit" => {
                schedule[1]["cacheWriteByLifetime"]["twelveHourNanoPerToken"] =
                    json!(1_000_000_001_u64)
            }
            "unknown" => schedule[0]["reasoningNanoPerToken"] = json!(1),
            "no-write" => {
                schedule[0]
                    .as_object_mut()
                    .unwrap()
                    .remove("cacheWriteNanoPerToken");
            }
            "lifetime-base" => {
                model["cacheWriteByLifetime"] =
                    json!({"fiveMinuteNanoPerToken":1,"oneHourNanoPerToken":1})
            }
            "missing-read" => {
                schedule[0]
                    .as_object_mut()
                    .unwrap()
                    .remove("cacheReadNanoPerToken");
            }
            "foreign" => {
                schedule[1]["cacheWriteByLifetime"] =
                    json!({"fiveMinuteNanoPerToken":1,"oneHourNanoPerToken":1})
            }
            _ => unreachable!(),
        }
        body["rates"][0] = model;
        assert!(
            s.publish_price_response(SOURCE, &sign(&f, body), 200)
                .is_err(),
            "{bad}"
        );
    }
    s.publish_price_response(SOURCE, &sign(&f, catalog("model", 100, 1)), 200)
        .unwrap();
}

#[test]
fn r1491_per_service_prices_are_not_available_to_unsigned_flat_or_messages_consumers() {
    let (_f, mut s) = rates();
    for version in ["operator", "signed:fixture:2"] {
        let mut body = catalog("model", 100, 2);
        body["rates"][0]["pricingVersion"] = json!(version);
        let raw = serde_json::to_vec(&body["rates"]).unwrap();
        assert!(parse_response(&raw).is_err());
        let rows: Vec<ModelPriceRate> = serde_json::from_slice(&raw).unwrap();
        assert!(s.save_pricing_table(version, &rows, 200).is_err());
        assert!(calculate_cost(&TokenUsage::default(), &rows[0]).is_none());
    }
    let snap = s.latest_pricing_snapshot();
    for model in ["model", "model-long"] {
        assert!(snap.estimate(model, [0; 6], Basis::Total).is_none());
    }
    assert!(matches!(
        s.reference_cost_at(
            &snap.version,
            snap.window_id,
            "model",
            220,
            [0; 6],
            Basis::Total
        ),
        Some(ReferenceCost::RequiresResponse)
    ));
}

#[test]
fn r1491_actual_tier_prices_all_channels_once_and_never_guesses_a_service() {
    let (_f, s) = rates();
    let snap = s.latest_pricing_snapshot();
    let rate = snap.reference_rate_at("model", 220).unwrap();
    for (tier, amount) in [
        (1, Some(168)),
        (2, Some(1311)),
        (4, Some(581)),
        (0, None),
        (3, None),
        (5, None),
        (6, None),
        (7, None),
        (u32::MAX, None),
    ] {
        assert_eq!(rate.response_nano(counts(tier)), amount, "{tier}");
    }
    let mut zero = counts(4);
    zero.ordinary = 0;
    assert_eq!(rate.response_nano(zero), Some(0));
}

#[test]
fn r1491_lifetime_prices_reject_an_unknown_or_contradictory_write_split() {
    let (_f, s) = rates();
    let snap = s.latest_pricing_snapshot();
    let rate = snap.reference_rate_at("model", 220).unwrap();
    let mut data = counts(2);
    data.lifetimes = None;
    assert_eq!(rate.response_nano(data), None);
    data.tier = 1;
    assert_eq!(rate.response_nano(data), Some(168));
    data.lifetimes = Some((7, 1));
    assert_eq!(rate.response_nano(data), None);
    data.tier = 2;
    assert_eq!(rate.response_nano(data), None);
    data.writes = 0;
    data.lifetimes = None;
    assert_eq!(rate.response_nano(data), Some(1196));
}

#[test]
fn r1491_reference_can_be_reloaded_only_for_the_original_public_key_and_observation_window() {
    let (f, mut s) = rates();
    let first = s.latest_pricing_snapshot();
    let lookup = |s: &OrchestrationStore, at: i64| {
        s.pricing_snapshot_for_observation(&first.version, first.window_id)?
            .reference_rate_at("model", at)?
            .response_nano(counts(2))
    };
    assert_eq!(lookup(&s, 99), None);
    assert_eq!(lookup(&s, 100), Some(1311));
    assert_eq!(lookup(&s, 600_100), None);
    f.publish(&mut s, "other", 200, 2);
    assert_eq!(lookup(&s, 200), Some(1311));
    f.revoke();
    assert_eq!(lookup(&s, 200), None);
}

#[path = "response_price_gap_tests.rs"]
mod calendar;

#[path = "pricing_handover_tests.rs"]
mod handover;
