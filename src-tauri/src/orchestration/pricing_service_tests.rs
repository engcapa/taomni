//! The signed test source is local and disposable. None of the prices below
//! represent a provider's published price or an actual charge.
use super::*;
use crate::orchestration::usage_ledger::messages::{Measurement, Profile};

fn schedule(seq: i64) -> Value {
    let mut root = feed(seq, 3, 5);
    root["messagesPricing"] = json!("perService");
    root["rates"][0]["messagesByService"] = json!([
        {"serviceTier":"standard","speed":"standard","inputNanoPerToken":2,"cacheReadNanoPerToken":1,
         "cacheWriteNanoPerToken":5,"outputNanoPerToken":7},
        {"serviceTier":"priority","speed":"fast","inputNanoPerToken":11,"cacheReadNanoPerToken":3,
         "cacheWriteByLifetime":{"fiveMinuteNanoPerToken":13,"oneHourNanoPerToken":19},
         "outputNanoPerToken":23},
        {"serviceTier":"batch","speed":"standard","inputNanoPerToken":1,"cacheReadNanoPerToken":0,
         "cacheWriteNanoPerToken":2,"outputNanoPerToken":4}
    ]);
    root
}

fn rates() -> (Fixture, OrchestrationStore) {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
    s.publish_price_response(SOURCE, &sign(&f, schedule(1)), 200)
        .unwrap();
    (f, s)
}

fn observed(tier: Option<i64>, speed: Option<i64>) -> Measurement {
    Measurement {
        basis: Basis::Reported,
        profile: Profile {
            tier,
            speed,
            thinking_at: None,
        },
    }
}

#[test]
fn r1351_signed_service_rows_require_mode_unique_pairs_and_complete_bounded_channels() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
    for case in [
        "absent",
        "unpaired",
        "null",
        "unknown",
        "empty",
        "nullRows",
        "dup",
        "tier",
        "speed",
        "incomplete",
        "read",
        "extra",
        "negative",
        "tooLarge",
        "both",
        "half",
        "bound",
        "nested",
    ] {
        let mut root = schedule(1);
        let rows = &mut root["rates"][0]["messagesByService"];
        match case {
            "absent" => {
                root.as_object_mut().unwrap().remove("messagesPricing");
            }
            "unpaired" => {
                root["rates"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("messagesByService");
            }
            "null" => root["messagesPricing"] = Value::Null,
            "unknown" => root["messagesPricing"] = json!("priority"),
            "empty" => *rows = json!([]),
            "nullRows" => *rows = Value::Null,
            "dup" => rows[2] = rows[1].clone(),
            "tier" => rows[0]["serviceTier"] = json!("default"),
            "speed" => rows[2]["speed"] = json!("FAST"),
            "incomplete" => {
                rows[0]
                    .as_object_mut()
                    .unwrap()
                    .remove("cacheWriteNanoPerToken");
            }
            "read" => rows[1]["cacheReadNanoPerToken"] = Value::Null,
            "extra" => rows[0]["currency"] = json!("USD"),
            "negative" => rows[0]["inputNanoPerToken"] = json!(-1),
            "tooLarge" => rows[1]["outputNanoPerToken"] = json!(1_000_000_001),
            "both" => rows[1]["cacheWriteNanoPerToken"] = json!(13),
            "half" => {
                rows[1]["cacheWriteByLifetime"]
                    .as_object_mut()
                    .unwrap()
                    .remove("fiveMinuteNanoPerToken");
            }
            "bound" => {
                rows[1]["cacheWriteByLifetime"]["oneHourNanoPerToken"] = json!(1_000_000_001)
            }
            "nested" => rows[1]["messagesByService"] = json!([]),
            _ => unreachable!(),
        }
        assert!(
            s.publish_price_response(SOURCE, &sign(&f, root), 200)
                .is_err(),
            "{case}"
        );
    }
    s.publish_price_response(SOURCE, &sign(&f, schedule(1)), 200)
        .unwrap();
}

#[test]
fn r1351_unsigned_prices_and_fallback_cannot_reuse_a_service_schedule() {
    let (_f, mut s) = rates();
    let mut item = schedule(2);
    let row = &mut item["rates"][0];
    row.as_object_mut().unwrap().remove("cacheWriteByLifetime");
    row["cacheWriteNanoPerToken"] = json!(1);
    row["messagesByService"].as_array_mut().unwrap().remove(1);
    let rows = &mut item["rates"];
    for version in ["operator", "signed:fixture:2"] {
        rows[0]["pricingVersion"] = json!(version);
        let raw = serde_json::to_vec(rows).unwrap();
        assert!(parse_response(&raw).is_err());
        let decoded: Vec<ModelPriceRate> = serde_json::from_slice(&raw).unwrap();
        assert!(s.save_pricing_table(version, &decoded, 230).is_err());
        assert!(
            calculate_cost(
                &TokenUsage {
                    input_tokens: 1,
                    cached_input_tokens: 0,
                    cache_write_tokens: 0,
                    output_tokens: 0,
                    reasoning_output_tokens: 0
                },
                &decoded[0]
            )
            .is_none()
        );
    }
    let snap = s.latest_pricing_snapshot();
    assert!(
        snap.estimate("model-new", [1; 6], observed(Some(1), Some(1)))
            .is_none()
    );
}

#[test]
fn r1351_only_exact_pairs_select_prices_and_reasoning_is_not_counted_twice() {
    let (_f, s) = rates();
    let snap = s.latest_pricing_snapshot();
    // 3 input, 7 reads, 6 short writes, 4 long writes and 2 output.
    for (tier, speed, amount) in [(1, 1, 77), (2, 2, 254), (3, 1, 31)] {
        let cost = snap
            .estimate(
                "model",
                [3, 7, 6, 4, 2, 1],
                observed(Some(tier), Some(speed)),
            )
            .unwrap();
        assert_eq!(cost.total_nano_usd, amount);
        assert!(!cost.used_cache_fallback);
    }
    for (tier, speed) in [
        (None, None),
        (Some(2), None),
        (None, Some(2)),
        (Some(2), Some(1)),
        (Some(-1), Some(2)),
        (Some(3), Some(-1)),
        (Some(4), Some(1)),
    ] {
        assert!(
            snap.estimate("model", [0; 6], observed(tier, speed))
                .is_none()
        );
    }
}

#[test]
fn r1351_legacy_prices_apply_only_to_ordinary_or_unclassified_evidence() {
    let (_f, s) = setup();
    let snap = s.latest_pricing_snapshot();
    for (tier, speed, priced) in [
        (None, None, true),
        (Some(1), None, true),
        (Some(1), Some(1), true),
        (Some(2), None, false),
        (Some(3), Some(1), false),
        (None, Some(2), false),
        (Some(-1), Some(1), false),
    ] {
        let cost = snap.estimate("model", [3, 0, 0, 0, 0, 0], observed(tier, speed));
        assert_eq!(cost.map(|c| c.total_nano_usd), priced.then_some(21));
    }
}

// Ledger cases use the real orchestration schema and reservation store.
#[test]
fn r1351_missing_either_service_field_keeps_the_hold_until_the_original_window_matches() {
    let (f, mut s) = rates();
    reserve(&mut s);
    s.upsert_measured_usage(&record(6, 4), observed(Some(2), None), 211)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
    assert_eq!(
        (
            r.estimated_records,
            r.messages_price_gap_records,
            r.cache_write_price_gap_records,
            r.pricing_gap_count
        ),
        (0, 1, 0, 1)
    );
    finish(&mut s);
    assert_eq!(s.query_budget_status("scope").unwrap().unknown_nano, "300");
    let mut replacement = schedule(2);
    replacement["rates"][0]["messagesByService"][1]["cacheWriteByLifetime"]["oneHourNanoPerToken"] =
        json!(7);
    s.publish_price_response(SOURCE, &sign(&f, replacement), 250)
        .unwrap();
    s.upsert_measured_usage(&record(6, 4), observed(None, Some(2)), 270)
        .unwrap();
    s.reconcile_dispatch_budgets_from_ledger("dispatch", 275)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 280).unwrap();
    assert_eq!(r.known_estimated_nano_usd, "154");
    assert_eq!(r.messages_price_gap_records, 0);
    let status = s.query_budget_status("scope").unwrap();
    assert_eq!(status.unknown_nano, "0");
    assert_eq!(status.settled_nano, "154");
}

#[test]
fn r1351_price_gaps_identify_the_first_missing_dimension_and_never_double_count() {
    let (_f, mut s) = rates();
    let mut input = observed(Some(2), None);
    input.basis = Basis::Total;
    s.upsert_measured_usage(&record(10, 0), input, 211).unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
    assert_eq!(
        (
            r.messages_price_gap_records,
            r.cache_write_price_gap_records,
            r.pricing_gap_count
        ),
        (1, 0, 1)
    );
    input.profile.speed = Some(2);
    s.upsert_measured_usage(&record(10, 0), input, 221).unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 224).unwrap();
    assert_eq!(
        (
            r.messages_price_gap_records,
            r.cache_write_price_gap_records,
            r.pricing_gap_count
        ),
        (0, 1, 1)
    );
    s.upsert_measured_usage(&record(6, 4), observed(Some(2), Some(2)), 225)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 230).unwrap();
    assert_eq!(
        (
            r.known_estimated_nano_usd.as_str(),
            r.messages_price_gap_records,
            r.cache_write_price_gap_records,
            r.pricing_gap_count
        ),
        ("154", 0, 0, 0)
    );
}

#[test]
fn r1351_mismatched_cached_cost_or_changed_service_cannot_release_a_reservation() {
    for change in [
        "messages_tier=NULL",
        "messages_speed=-1",
        "messages_speed=1",
        "messages_speed=1,messages_tier=3",
        "estimated_cost_nano='0'",
        "estimated_cost_nano='38'",
    ] {
        let (_f, mut s) = rates();
        reserve(&mut s);
        s.upsert_measured_usage(&record(6, 4), observed(Some(2), Some(2)), 211)
            .unwrap();
        assert_eq!(
            s.conn
                .execute(&format!("UPDATE usage_records SET {change}"), [])
                .unwrap(),
            1
        );
        let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
        assert_eq!(
            (r.estimated_records, r.pricing_gap_count),
            (0, 1),
            "{change}"
        );
        finish(&mut s);
        let status = s.query_budget_status("scope").unwrap();
        assert_eq!(status.unknown_nano, "300", "{change}");
        assert_eq!(status.settled_nano, "0", "{change}");
    }
}

#[test]
fn r1351_conflicting_service_never_selects_the_last_report_but_retains_a_provider_charge() {
    let (_f, mut s) = rates();
    reserve(&mut s);
    for (i, tier) in [1, 3, 1].into_iter().enumerate() {
        s.upsert_measured_usage(&record(6, 4), observed(Some(tier), Some(1)), 211 + i as i64)
            .unwrap();
    }
    let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
    assert_eq!((r.estimated_records, r.messages_price_gap_records), (0, 1));
    finish(&mut s);
    assert_eq!(s.query_budget_status("scope").unwrap().unknown_nano, "300");
    let mut bill = record(6, 4);
    bill.reported_cost_nano = Some(83);
    s.upsert_measured_usage(&bill, observed(None, None), 240)
        .unwrap();
    s.reconcile_dispatch_budgets_from_ledger("dispatch", 241)
        .unwrap();
    let status = s.query_budget_status("scope").unwrap();
    assert_eq!(status.unknown_nano, "0");
    assert_eq!(status.settled_nano, "83");
    let r = s.query_usage_summary(None, None, None, 0, 245).unwrap();
    assert_eq!(
        (
            r.reported_records,
            r.estimated_records,
            r.messages_price_gap_records
        ),
        (1, 0, 1)
    );
}
