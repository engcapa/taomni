//! Authorized transcript import uses event time for both calendar and price.
use super::*;
use crate::orchestration::pricing_table::BUILTIN_PRICE_EFFECTIVE_MS as START;
use serde_json::json;

const NOW: i64 = START + 12_345;
fn message() -> Value {
    json!({"sessionId":"session","requestId":"r","message":{"id":"m","model":"claude-sonnet-4",
        "usage":{"input_tokens":2,"advisor_usage":{"input_tokens":3}}}})
}
fn claude(row: &Value) -> Option<Vec<(CanonicalUsageInput, Measurement)>> {
    parse_claude_jsonl_entry(row, "acct", "file", 1, 1, NOW)
}
fn codex(c: &mut CodexCumulativeCursor, row: Value) -> Option<Vec<CanonicalUsageInput>> {
    parse_codex_jsonl_entry(&row, "acct", "file", 1, 1, c, NOW)
}

#[test]
fn r2646_invalid_event_cannot_pin_a_repaired_pair_to_the_import_day_or_price() {
    let mut store = OrchestrationStore::open_in_memory("observation").unwrap();
    let mut line = message();
    for stamp in ["damaged", "2026-12-24T23:59:59.999Z"] {
        line["timestamp"] = json!(stamp);
        for (record, measurement) in claude(&line).unwrap_or_default() {
            store
                .upsert_measured_usage(&record, measurement, NOW)
                .unwrap();
        }
    }
    let today = store
        .query_usage_summary(Some(START), None, None, 0, NOW)
        .unwrap();
    assert_eq!((today.total_tokens, today.estimated_records), (0, 0));
    let prior = store
        .query_usage_summary(None, Some(START - 1), None, 0, NOW)
        .unwrap();
    assert_eq!((prior.total_tokens, prior.advisor_record_count), (5, 1));
    assert_eq!((prior.estimated_records, prior.pricing_gap_count), (2, 2));
    assert_eq!(prior.known_estimated_nano_usd, "15000");
    assert_eq!(prior.reported_records, 0);
}

#[test]
fn r2647_claude_event_preserves_offset_and_best_compatible_precision() {
    for (stamp, ms) in [
        ("2026-12-25T01:00:00+01:00", 925),
        ("2026-12-24T19:00:00.1-05:00", 197),
        ("2026-12-25T00:00:00.12Z", 129),
        ("2026-12-25T00:00:00.123456Z", 123),
    ] {
        let mut row = message();
        row["timestamp"] = json!(stamp);
        row["timestampMs"] = json!(START + ms);
        let both = claude(&row).unwrap();
        assert_eq!(both.len(), 2);
        assert!(both.iter().all(|(r, _)| r.observed_at_ms == START + ms));
    }
    let mut row = message();
    assert_eq!(claude(&row).unwrap()[0].0.observed_at_ms, NOW);
    row["timestampMs"] = json!(0);
    assert_eq!(claude(&row).unwrap()[1].0.observed_at_ms, 0);
}

#[test]
fn r2647_claude_disagreement_or_malformed_time_rejects_the_whole_pair() {
    for (stamp, ms) in [
        ("2026-12-24T23:59:59Z", 0),
        ("2026-12-25T00:00:00.1Z", 200),
        ("2026-12-25T00:00:00.13Z", 129),
        ("2026-12-25T00:00:00.137Z", 138),
        ("2026-12-25T00:00:00", 0),
    ] {
        let mut row = message();
        row["timestamp"] = json!(stamp);
        row["timestampMs"] = json!(START + ms);
        assert!(claude(&row).is_none(), "{stamp}");
    }
    for bad in [
        json!(null),
        json!(false),
        json!("12"),
        json!(-1),
        json!(1.5),
        json!(i64::MAX),
    ] {
        let mut row = message();
        row["timestampMs"] = bad;
        assert!(claude(&row).is_none());
        row["timestamp"] = json!("2026-12-25T00:00:00Z");
        assert!(claude(&row).is_none());
    }
}

#[test]
fn r2648_explicit_codex_response_rejects_false_time_without_losing_legacy_defaults() {
    let mut c = CodexCumulativeCursor::default();
    let mut row = json!({"session_id":"session","response_id":"r","model":"gpt-5-codex",
        "usage":{"input_tokens":6,"output_tokens":4}});
    assert_eq!(codex(&mut c, row.clone()).unwrap()[0].observed_at_ms, NOW);
    row["timestamp"] = json!("2026-12-25T02:00:00.007+02:00");
    assert_eq!(
        codex(&mut c, row.clone()).unwrap()[0].observed_at_ms,
        START + 7
    );
    row.as_object_mut().unwrap().remove("timestamp");
    for bad in [
        json!("missing"),
        json!(null),
        json!(-1),
        json!(1.25),
        json!(i64::MAX),
    ] {
        row["timestamp_ms"] = bad;
        assert!(codex(&mut c, row.clone()).is_none());
    }
    row["timestamp_ms"] = json!(START + 123);
    row["timestamp"] = json!("2026-12-25T00:00:00Z");
    assert_eq!(
        codex(&mut c, row.clone()).unwrap()[0].observed_at_ms,
        START + 123
    );
    row["timestamp"] = json!("2026-12-24T23:59:59Z");
    assert!(codex(&mut c, row).is_none());
}

#[test]
fn r2648_structured_response_still_needs_original_time_and_calendar_range() {
    let mut c = CodexCumulativeCursor::default();
    let mut row = json!({"type":"token_usage_record","payload":{"thread_id":"t","turn_id":"a",
        "response_id":"r","model":"gpt-5-codex","usage":{"input_tokens":1,"output_tokens":2}}});
    row["timestamp"] = json!("9999-12-31T23:59:59Z");
    assert!(codex(&mut c, row.clone()).is_none());
    row.as_object_mut().unwrap().remove("timestamp");
    row["timestamp_ms"] = json!(START + 125);
    assert!(codex(&mut c, row.clone()).is_none());
    row["timestamp"] = json!("2026-12-25T00:00:00.126Z");
    assert!(codex(&mut c, row.clone()).is_none());
    row["timestamp"] = json!("2026-12-25T00:00:00.125Z");
    assert_eq!(codex(&mut c, row).unwrap()[0].observed_at_ms, START + 125);
}

#[test]
fn r2649_invalid_counter_time_requires_a_new_baseline_before_any_delta() {
    let mut c = CodexCumulativeCursor::default();
    let counter = |n: i64, ms: i64| {
        json!({"type":"token_count","session_id":"s","timestamp_ms":ms,
        "info":{"total_token_usage":{"input_tokens":n,"output_tokens":0}}})
    };
    assert_eq!(
        codex(&mut c, counter(3, START)).unwrap()[0].non_cached_input,
        3
    );
    assert!(codex(&mut c, counter(8, i64::MAX)).is_none());
    let baseline = codex(&mut c, counter(14, START + 1)).unwrap().remove(0);
    assert_eq!(baseline.usage_quality, "unallocated");
    assert_eq!(baseline.non_cached_input, 0);
    let next = codex(&mut c, counter(16, START + 2)).unwrap().remove(0);
    assert_eq!(next.usage_quality, "confirmed");
    assert_eq!(next.non_cached_input, 2);
}

#[test]
fn r2649_rollout_snapshot_disagreement_never_advances_the_cumulative_counter() {
    let mut c = CodexCumulativeCursor::default();
    codex(&mut c, json!({"type":"session_meta","payload":{"id":"s"}})).unwrap();
    codex(
        &mut c,
        json!({"type":"turn_context","payload":{"turn_id":"turn","model":"gpt-5-codex"}}),
    )
    .unwrap();
    let sample = |total: i64, last: i64, stamp: i64| {
        json!({
            "timestamp":"2026-12-25T00:00:00Z","timestamp_ms":stamp,"type":"event_msg",
            "payload":{"type":"token_count","info":{
                "total_token_usage":{"input_tokens":total,"output_tokens":0},
                "last_token_usage":{"input_tokens":last,"output_tokens":0}
            }}
        })
    };
    let first = codex(&mut c, sample(3, 3, START + 1)).unwrap().remove(0);
    assert_eq!(first.usage_quality, "snapshot");
    assert_eq!(first.observed_at_ms, START + 1);
    assert!(codex(&mut c, sample(8, 5, START - 1)).is_none());
    let baseline = codex(&mut c, sample(14, 6, START + 2)).unwrap().remove(0);
    assert_eq!(baseline.usage_quality, "unallocated");
    assert_eq!(baseline.non_cached_input, 0);
    let next = codex(&mut c, sample(16, 2, START + 3)).unwrap().remove(0);
    assert_eq!(next.usage_quality, "snapshot");
    assert_eq!(next.non_cached_input, 2);
}
