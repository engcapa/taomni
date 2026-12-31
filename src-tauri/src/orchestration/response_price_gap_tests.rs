//! A raw Codex log never supplies the actual Responses tier. Keep its price
//! gap out of the Messages speed and cache lifetime buckets.
use super::*;
use crate::orchestration::usage_ledger::CanonicalUsageInput;

fn observation() -> CanonicalUsageInput {
    CanonicalUsageInput {
        record_key: "observed".into(),
        source_kind: "codex_jsonl".into(),
        provider_instance: "codex".into(),
        account_scope: "account".into(),
        model: "model".into(),
        session_id: "thread".into(),
        turn_id: Some("turn".into()),
        request_id: Some("response".into()),
        dispatch_id: None,
        category: "primary".into(),
        non_cached_input: 83,
        cache_read: 10,
        cache_write_5m: 7,
        cache_write_1h: 0,
        output: 11,
        reasoning: 4,
        usage_quality: "confirmed".into(),
        reported_cost_nano: None,
        observed_at_ms: 210,
        correction_reason: None,
    }
}

#[test]
fn r1501_raw_codex_log_has_one_response_gap_and_no_messages_or_duration_gap() {
    let (_f, mut s) = rates();
    s.upsert_measured_usage(&observation(), Basis::Total, 211)
        .unwrap();
    for filter in [None, Some("codex_jsonl")] {
        let report = s.query_usage_summary(None, None, filter, 0, 250).unwrap();
        assert_eq!(
            (
                report.messages_price_gap_records,
                report.responses_price_gap_records,
                report.cache_write_price_gap_records,
                report.pricing_gap_count
            ),
            (0, 1, 0, 1)
        );
        assert_eq!((report.estimated_records, report.reported_records), (0, 0));
        assert_eq!(
            (
                report.total_output,
                report.total_reasoning,
                report.total_cache_write
            ),
            (11, 4, 7)
        );
        assert_eq!(
            serde_json::to_value(report).unwrap()["responsesPriceGapRecords"],
            1
        );
    }
    for report in [
        s.query_usage_summary(None, None, Some("claude_jsonl"), 0, 250)
            .unwrap(),
        s.query_usage_summary(Some(211), Some(250), None, 0, 250)
            .unwrap(),
    ] {
        assert_eq!(
            (report.pricing_gap_count, report.responses_price_gap_records),
            (0, 0)
        );
    }
}

#[test]
fn r1501_response_gap_ignores_forged_estimates_and_preserves_the_reported_charge() {
    let (_f, mut s) = rates();
    let mut row = observation();
    row.reported_cost_nano = Some(47);
    s.upsert_measured_usage(&row, Basis::Total, 211).unwrap();
    for estimate in ["0", "1311", "123456"] {
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE usage_records SET price_quality='priced',estimated_cost_nano=?1",
                    [estimate]
                )
                .unwrap(),
            1
        );
        let report = s.query_usage_summary(None, None, None, 0, 240).unwrap();
        assert_eq!((report.estimated_records, report.reported_records), (0, 1));
        assert_eq!(
            (report.responses_price_gap_records, report.pricing_gap_count),
            (1, 1)
        );
        assert_eq!(report.known_reported_nano_usd, "47");
        assert_eq!(report.known_estimated_nano_usd, "0");
    }
}

#[test]
fn r1501_only_a_verified_exact_rate_can_classify_the_response_gap() {
    let (f, mut s) = rates();
    s.upsert_measured_usage(&observation(), Basis::Total, 211)
        .unwrap();
    let gaps = |s: &OrchestrationStore| {
        let r = s.query_usage_summary(None, None, None, 0, 240).unwrap();
        (
            r.responses_price_gap_records,
            r.messages_price_gap_records,
            r.pricing_gap_count,
        )
    };
    assert_eq!(gaps(&s), (1, 0, 1));
    assert_eq!(
        s.conn
            .execute("UPDATE usage_records SET model='model-family'", [])
            .unwrap(),
        1
    );
    assert_eq!(gaps(&s), (0, 0, 1));
    assert_eq!(
        s.conn
            .execute("UPDATE usage_records SET model='model'", [])
            .unwrap(),
        1
    );
    assert_eq!(gaps(&s), (1, 0, 1));
    f.revoke();
    assert_eq!(gaps(&s), (0, 0, 1));
}

#[test]
fn r1501_excluded_or_snapshot_records_never_repeat_as_missing_response_rates() {
    let (_f, mut s) = rates();
    s.upsert_measured_usage(&observation(), Basis::Total, 211)
        .unwrap();
    for quality in ["ambiguous", "unallocated", "snapshot"] {
        assert_eq!(
            s.conn
                .execute("UPDATE usage_records SET usage_quality=?1", [quality])
                .unwrap(),
            1
        );
        let report = s.query_usage_summary(None, None, None, 0, 250).unwrap();
        assert_eq!(report.responses_price_gap_records, 0, "{quality}");
        assert_eq!(report.pricing_gap_count, 1, "{quality}");
    }
}
