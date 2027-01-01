//! R36 regression: malformed data never replaces a reference price and stale
//! or unverified estimates do not release budget holds. No external credentials.
use super::{
    pricing_table,
    store::OrchestrationStore,
    usage_ledger::{CanonicalUsageInput, DEFAULT_PRICING_VERSION, default_pricing_rates},
};

fn custom_rates() -> Vec<super::usage::ModelPriceRate> {
    let mut r = default_pricing_rates();
    for rate in &mut r {
        rate.pricing_version = "operator-v1".into();
    }
    r
}

#[test]
fn malformed_pricing_and_reused_version_preserve_previous_table() {
    let mut s = OrchestrationStore::open_in_memory("pricing").unwrap();
    let valid = custom_rates();
    s.save_pricing_table("operator-v1", &valid, 1000).unwrap();
    let previous = s.load_latest_pricing(1001);
    assert!(s.save_pricing_table("operator-v2", &[], 1100).is_err());
    let mut malformed = valid.clone();
    malformed[0].currency = "EUR".into();
    assert!(
        s.save_pricing_table("operator-v1", &malformed, 1100)
            .is_err()
    );
    malformed = valid.clone();
    malformed[0].input_nano_per_token = u128::MAX;
    assert!(
        s.save_pricing_table("operator-v1", &malformed, 1100)
            .is_err()
    );
    malformed = valid.clone();
    malformed[1].model_id = valid[0].model_id.to_ascii_uppercase();
    assert!(
        s.save_pricing_table("operator-v1", &malformed, 1100)
            .is_err()
    );
    malformed = valid.clone();
    malformed[0].pricing_version = "mixed".into();
    assert!(
        s.save_pricing_table("operator-v1", &malformed, 1100)
            .is_err()
    );
    malformed = valid.clone();
    malformed[0].input_nano_per_token += 1;
    assert!(
        s.save_pricing_table("operator-v1", &malformed, 1100)
            .is_err()
    );
    let mut spoof = default_pricing_rates();
    spoof[0].input_nano_per_token = 0;
    assert!(
        s.save_pricing_table(DEFAULT_PRICING_VERSION, &spoof, 1100)
            .is_err()
    );
    assert_eq!(s.load_latest_pricing(1001), previous);
    assert!(
        pricing_table::parse_response(&vec![b' '; pricing_table::MAX_PRICING_BYTES + 1]).is_err()
    );
    assert!(pricing_table::parse_response(b"[]").is_err());
    assert!(pricing_table::parse_response(&serde_json::to_vec(&valid).unwrap()).is_ok());
}

fn estimate() -> CanonicalUsageInput {
    CanonicalUsageInput {
        record_key: "row".into(),
        source_kind: "claude_jsonl".into(),
        provider_instance: "claude-code".into(),
        account_scope: "manual".into(),
        model: "claude-sonnet-4".into(),
        session_id: "s".into(),
        turn_id: Some("turn-1".into()),
        request_id: Some("request".into()),
        dispatch_id: Some("d".into()),
        category: "primary".into(),
        non_cached_input: 1,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 1,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: None,
        observed_at_ms: 1001,
        correction_reason: None,
    }
}

#[test]
fn stale_and_unverified_price_never_release_holds_but_reported_cost_can_settle() {
    let expiry = pricing_table::BUILTIN_PRICE_EXPIRY_MS;
    for (now, custom, expected_quality) in [
        (expiry + 1, false, "stale_price"),
        (1001, true, "unverified_price"),
    ] {
        let mut s = OrchestrationStore::open_in_memory("stale").unwrap();
        if custom {
            s.save_pricing_table("operator-v1", &custom_rates(), now - 1)
                .unwrap();
        } else {
            s.save_pricing_table(DEFAULT_PRICING_VERSION, &default_pricing_rates(), now)
                .unwrap();
        }
        s.set_budget_policy("scope", 100_000, None, now).unwrap();
        s.reserve_budget_turn("scope", "d", "turn-1", Some(50_000), true, now)
            .unwrap();
        let mut item = estimate();
        item.observed_at_ms = now;
        s.upsert_canonical_usage(&item, now).unwrap();
        let quality: String = s
            .conn
            .query_row(
                "SELECT price_quality FROM usage_records WHERE record_key='row'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(quality, expected_quality);
        // Old versions might have mislabeled such estimates as 'priced'. The
        // settlement edge independently checks the recorded reference version.
        s.conn
            .execute(
                "UPDATE usage_records SET price_quality='priced' WHERE record_key='row'",
                [],
            )
            .unwrap();
        s.settle_dispatch_budgets("d", "settled", now + 1).unwrap();
        let held = s.query_budget_status("scope").unwrap();
        assert_eq!(held.unknown_nano, "50000");
        assert_eq!(held.settled_nano, "0");
        item.reported_cost_nano = Some(20_000);
        s.upsert_canonical_usage(&item, now + 2).unwrap();
        s.settle_dispatch_budgets("d", "settled", now + 3).unwrap();
        let settled = s.query_budget_status("scope").unwrap();
        assert_eq!(settled.unknown_nano, "0");
        assert_eq!(settled.settled_nano, "20000");
    }
    let mut s = OrchestrationStore::open_in_memory("fresh").unwrap();
    let fresh = expiry - 1000;
    s.set_budget_policy("scope", 100_000, None, fresh).unwrap();
    s.reserve_budget_turn("scope", "d", "turn-1", Some(50_000), true, fresh)
        .unwrap();
    let mut item = estimate();
    item.observed_at_ms = fresh + 1;
    s.upsert_canonical_usage(&item, fresh + 1).unwrap();
    s.settle_dispatch_budgets("d", "settled", fresh + 2)
        .unwrap();
    assert_eq!(
        s.query_budget_status("scope").unwrap().settled_nano,
        "18000"
    );
}

#[test]
fn unverified_model_family_estimate_is_not_a_settlement_reference() {
    let mut s = OrchestrationStore::open_in_memory("model").unwrap();
    let now = pricing_table::BUILTIN_PRICE_EXPIRY_MS - 1000;
    s.set_budget_policy("scope", 100_000, None, now).unwrap();
    s.reserve_budget_turn("scope", "d", "turn-1", Some(50_000), true, now)
        .unwrap();
    let mut item = estimate();
    item.observed_at_ms = now + 1;
    item.model = "claude-sonnet-4-unverified".into();
    s.upsert_canonical_usage(&item, now + 1).unwrap();
    let (quality, cost): (String, Option<String>) = s
        .conn
        .query_row(
            "SELECT price_quality,estimated_cost_nano FROM usage_records WHERE record_key='row'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(quality, "unverified_price");
    assert_eq!(cost.as_deref(), Some("18000"));
    s.conn
        .execute("UPDATE usage_records SET price_quality='priced'", [])
        .unwrap();
    s.settle_dispatch_budgets("d", "settled", now + 2).unwrap();
    assert_eq!(
        s.query_budget_status("scope").unwrap().unknown_nano,
        "50000"
    );
}

#[test]
fn conflicting_model_observations_cannot_reprice_a_canonical_request() {
    for cross_source in [false, true] {
        let mut s = OrchestrationStore::open_in_memory("pricing-identity").unwrap();
        let now = pricing_table::BUILTIN_PRICE_EXPIRY_MS - 1000;
        let mut original = estimate();
        original.model = "claude-opus-4".into();
        original.observed_at_ms = now;
        if cross_source {
            original.source_kind = "realtime_provisional".into();
            original.usage_quality = "provisional".into();
        }
        s.upsert_canonical_usage(&original, now).unwrap();
        let mut replay = original.clone();
        replay.model = "claude-sonnet-4".into();
        if cross_source {
            replay.record_key = "confirmed".into();
            replay.source_kind = "claude_jsonl".into();
            replay.usage_quality = "confirmed".into();
        }
        assert!(s.upsert_canonical_usage(&replay, now + 1).is_err());
        let stored: (String, String, i64) = s.conn.query_row(
            "SELECT model,estimated_cost_nano,(SELECT COUNT(*) FROM usage_records) FROM usage_records",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        ).unwrap();
        assert_eq!(stored, ("claude-opus-4".into(), "90000".into(), 1));
    }
}

#[test]
fn late_correction_keeps_original_pricing_snapshot() {
    let mut s = OrchestrationStore::open_in_memory("pricing-snapshot").unwrap();
    let now = pricing_table::BUILTIN_PRICE_EXPIRY_MS - 1000;
    let mut item = estimate();
    item.observed_at_ms = now;
    item.usage_quality = "provisional".into();
    item.source_kind = "realtime_provisional".into();
    s.upsert_canonical_usage(&item, now).unwrap();
    let mut new_rates = custom_rates();
    new_rates[0].input_nano_per_token = 100;
    s.save_pricing_table("operator-v1", &new_rates, now + 1001)
        .unwrap();
    item.record_key = "confirmed".into();
    item.source_kind = "claude_jsonl".into();
    item.usage_quality = "confirmed".into();
    item.observed_at_ms = now + 1002;
    item.non_cached_input = 2;
    s.upsert_canonical_usage(&item, now + 1002).unwrap();
    let stored: (String, String, String, i64) = s.conn.query_row(
        "SELECT pricing_version,price_quality,estimated_cost_nano,observed_at_ms FROM usage_records",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?,r.get(3)?))
    ).unwrap();
    assert_eq!(
        stored,
        (
            DEFAULT_PRICING_VERSION.into(),
            "priced".into(),
            "21000".into(),
            now
        )
    );
    s.set_budget_policy("scope", 100_000, None, now).unwrap();
    s.reserve_budget_turn("scope", "d", "turn-1", Some(50_000), true, now)
        .unwrap();
    s.settle_dispatch_budgets("d", "settled", now + 1003)
        .unwrap();
    assert_eq!(
        s.query_budget_status("scope").unwrap().settled_nano,
        "21000"
    );
}

#[test]
fn repeated_identical_price_refresh_preserves_previous_observation_window() {
    let mut s = OrchestrationStore::open_in_memory("pricing-refresh-history").unwrap();
    let first = 1_000;
    let second = first + pricing_table::PRICING_TTL_MS + 1;
    let rates = custom_rates();
    s.save_pricing_table("operator-v1", &rates, first).unwrap();
    let mut item = estimate();
    item.observed_at_ms = first + 1;
    item.usage_quality = "provisional".into();
    item.source_kind = "realtime_provisional".into();
    s.upsert_canonical_usage(&item, first + 1).unwrap();

    s.save_pricing_table("operator-v1", &rates, second).unwrap();
    assert!(!s.load_latest_pricing(second + 1).1);
    assert!(
        s.pricing_snapshot_for_version("operator-v1")
            .unwrap()
            .valid_at(first + 1)
    );

    item.source_kind = "claude_jsonl".into();
    item.usage_quality = "confirmed".into();
    item.non_cached_input = 2;
    s.upsert_canonical_usage(&item, second + 1).unwrap();
    let actual: (String, String, i64) = s.conn.query_row(
        "SELECT price_quality,estimated_cost_nano,observed_at_ms FROM usage_records WHERE record_key='row'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).unwrap();
    assert_eq!(
        actual,
        (
            "unverified_price".to_string(),
            "21000".to_string(),
            first + 1
        )
    );

    item.record_key = "another".into();
    item.request_id = Some("another-request".into());
    item.observed_at_ms = second + 2;
    s.upsert_canonical_usage(&item, second + 2).unwrap();
    item.non_cached_input = 3;
    s.upsert_canonical_usage(&item, second + pricing_table::PRICING_TTL_MS + 2)
        .unwrap();
    let quality: String = s
        .conn
        .query_row(
            "SELECT price_quality FROM usage_records WHERE record_key='another'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(quality, "unverified_price");
}

#[test]
fn same_millisecond_new_price_version_gets_current_pointer_without_rewriting_history() {
    let mut s = OrchestrationStore::open_in_memory("pricing-current-pointer").unwrap();
    let first = custom_rates();
    let mut second = first.clone();
    for rate in &mut second {
        rate.pricing_version = "a-later-request".into();
    }
    s.save_pricing_table("operator-v1", &first, 1000).unwrap();
    s.save_pricing_table("a-later-request", &second, 1000)
        .unwrap();
    assert_eq!(s.load_latest_pricing(1001).0, "a-later-request");
    assert!(
        s.pricing_snapshot_for_version("operator-v1")
            .unwrap()
            .valid_at(1001)
    );
    assert!(s.save_pricing_table("operator-v1", &first, 999).is_err());
    assert_eq!(s.load_latest_pricing(1001).0, "a-later-request");
}

#[test]
fn price_window_bindings_survive_backup_and_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.db");
    let restored = dir.path().join("restored.db");
    let mut s = OrchestrationStore::open(&source, "old").unwrap();
    let first = 1000;
    let second = first + pricing_table::PRICING_TTL_MS + 1;
    s.save_pricing_table("operator-v1", &custom_rates(), first)
        .unwrap();
    let mut item = estimate();
    item.dispatch_id = None;
    item.observed_at_ms = first + 1;
    s.upsert_canonical_usage(&item, first + 1).unwrap();
    s.save_pricing_table("operator-v1", &custom_rates(), second)
        .unwrap();
    s.backup_to_path(&restored).unwrap();
    drop(s);
    let mut s = OrchestrationStore::open(&restored, "new").unwrap();
    item.non_cached_input = 2;
    s.upsert_canonical_usage(&item, second + 1).unwrap();
    let actual: (String, i64, Option<i64>) = s.conn.query_row(
        "SELECT price_quality,observed_at_ms,pricing_window_id FROM usage_records WHERE record_key='row'",
        [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    ).unwrap();
    assert_eq!(actual.0, "unverified_price");
    assert_eq!(actual.1, first + 1);
    assert!(actual.2.is_some());
    assert!(!s.load_latest_pricing(second + 1).1);
}

#[test]
fn pricing_before_reference_effective_time_is_unknown() {
    let mut s = OrchestrationStore::open_in_memory("pricing-before").unwrap();
    let now = 1000;
    let mut item = estimate();
    item.observed_at_ms = now;
    s.upsert_canonical_usage(&item, now).unwrap();
    s.set_budget_policy("scope", 100_000, None, now).unwrap();
    s.reserve_budget_turn("scope", "d", "turn-1", Some(50_000), true, now)
        .unwrap();
    s.conn
        .execute("UPDATE usage_records SET price_quality='priced'", [])
        .unwrap();
    s.settle_dispatch_budgets("d", "settled", now + 1).unwrap();
    assert_eq!(
        s.query_budget_status("scope").unwrap().unknown_nano,
        "50000"
    );
}

#[test]
fn settlement_rejects_estimate_inconsistent_with_persisted_model_and_tokens() {
    let mut s = OrchestrationStore::open_in_memory("pricing-legacy-inconsistent").unwrap();
    let now = pricing_table::BUILTIN_PRICE_EXPIRY_MS - 1000;
    let mut item = estimate();
    item.observed_at_ms = now;
    s.upsert_canonical_usage(&item, now).unwrap();
    s.set_budget_policy("scope", 100_000, None, now).unwrap();
    s.reserve_budget_turn("scope", "d", "turn-1", Some(50_000), true, now)
        .unwrap();
    s.conn
        .execute("UPDATE usage_records SET estimated_cost_nano='1'", [])
        .unwrap();
    s.settle_dispatch_budgets("d", "settled", now + 1).unwrap();
    assert_eq!(
        s.query_budget_status("scope").unwrap().unknown_nano,
        "50000"
    );
}

#[test]
fn usage_summary_keeps_model_and_source_totals_and_pricing_gaps_on_wire() {
    let mut s = OrchestrationStore::open_in_memory("pricing-summary").unwrap();
    s.save_pricing_table("operator-v1", &custom_rates(), 1000)
        .unwrap();
    let mut item = estimate();
    item.reported_cost_nano = Some(20_000);
    s.upsert_canonical_usage(&item, 1001).unwrap();
    let summary =
        serde_json::to_value(s.query_usage_summary(None, None, None, 0, 1002).unwrap()).unwrap();
    assert_eq!(summary["pricingUnverified"], true);
    assert_eq!(summary["pricingGapCount"], 1);
    assert_eq!(summary["knownEstimatedNanoUsd"], "18000");
    assert_eq!(summary["knownReportedNanoUsd"], "20000");
    assert_eq!(summary["byModel"][0]["totalTokens"], 2);
    assert_eq!(summary["byModel"][0]["estimatedNanoUsd"], "18000");
    assert_eq!(summary["byModel"][0]["estimatedDisplayUsd"], "0.0000");
    assert_eq!(summary["byModel"][0]["pricingGaps"], 1);
    assert_eq!(summary["bySource"][0]["totalTokens"], 2);
    assert_eq!(summary["dailyBuckets"][0]["date"], "1970-01-01");
    assert_eq!(summary["dailyBuckets"][0]["nonCachedInput"], 1);
    assert_eq!(summary["dailyBuckets"][0]["output"], 1);
    assert_eq!(summary["dailyBuckets"][0]["totalTokens"], 2);
    assert_eq!(summary["dailyBuckets"][0]["estimatedNanoUsd"], "18000");
}

#[test]
fn r2550_operator_estimate_is_visible_but_cannot_claim_a_verified_reference() {
    let mut s = OrchestrationStore::open_in_memory("operator").unwrap();
    s.save_pricing_table("operator-v1", &custom_rates(), 1000)
        .unwrap();
    let mut row = estimate();
    row.dispatch_id = None;
    row.reported_cost_nano = Some(20000);
    s.upsert_canonical_usage(&row, 1001).unwrap();
    let read = || s.query_usage_summary(None, None, None, 0, 1002).unwrap();
    assert_eq!(read().known_estimated_nano_usd, "18000");
    for forged in ["priced", "estimated_fallback"] {
        s.conn
            .execute("UPDATE usage_records SET price_quality=?1", [forged])
            .unwrap();
        let report = read();
        assert_eq!(report.known_estimated_nano_usd, "0");
        assert_eq!(report.known_reported_nano_usd, "20000");
        assert_eq!(
            (
                report.estimated_records,
                report.fallback_records,
                report.pricing_gap_count
            ),
            (0, 0, 1)
        );
    }
}

#[test]
fn r2550_legacy_estimates_keep_the_original_version_even_without_a_window() {
    let mut s = OrchestrationStore::open_in_memory("legacy").unwrap();
    s.save_pricing_table("operator-v1", &custom_rates(), 1000)
        .unwrap();
    let mut row = estimate();
    row.dispatch_id = None;
    row.reported_cost_nano = Some(20000);
    s.upsert_canonical_usage(&row, 1001).unwrap();
    let read = || s.query_usage_summary(None, None, None, 0, 1002).unwrap();
    // Versions before schema v16 had no pricing_window_id.
    s.conn
        .execute("UPDATE usage_records SET pricing_window_id=NULL", [])
        .unwrap();
    assert_eq!(read().known_estimated_nano_usd, "18000");
    for quality in ["stale_price", "unverified_price"] {
        for (version, amount) in [
            (None, "18000"),
            (Some(""), "18000"),
            (Some("   "), "18000"),
            (Some("unknown"), "18000"),
            (Some("operator-v1"), "18001"),
        ] {
            s.conn.execute(
                "UPDATE usage_records SET pricing_version=?1,estimated_cost_nano=?2,price_quality=?3",
                rusqlite::params![version, amount, quality],
            ).unwrap();
            let report = read();
            assert_eq!(report.known_estimated_nano_usd, "0");
            assert_eq!(report.known_reported_nano_usd, "20000");
            assert_eq!((report.estimated_records, report.pricing_gap_count), (0, 1));
        }
    }
}
