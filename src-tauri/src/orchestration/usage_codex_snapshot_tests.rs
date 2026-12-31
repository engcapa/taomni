use super::*;
use serde_json::json;

fn flat(cur: &mut Cursor, vals: [u64; 5], last: Option<[u64; 5]>) -> Vec<CanonicalUsageInput> {
    let row = record(vals, last);
    let sample = Sample {
        account: "acct",
        file: "file",
        generation: 1,
        line_no: 1,
        fallback_ts: 100,
    };
    sample.flat(cur, &row).unwrap()
}

fn record(vals: [u64; 5], last: Option<[u64; 5]>) -> Value {
    let usage = |[input, read, write, output, reasoning]: [u64; 5]| {
        json!({
            "input_tokens":input,"cached_input_tokens":read,"cache_write_input_tokens":write,
            "output_tokens":output,"reasoning_output_tokens":reasoning,"total_tokens":input+output
        })
    };
    json!({"type":"token_count","session_id":"thread","model":"gpt-5-codex",
     "info":{"total_token_usage":usage(vals),"last_token_usage":last.map(usage)}})
}

fn gap(row: &CanonicalUsageInput, quality: &str, reason: &str) {
    assert_eq!(row.usage_quality, quality);
    assert_eq!(row.correction_reason.as_deref(), Some(reason));
    assert_eq!(
        (
            row.non_cached_input,
            row.cache_read,
            row.cache_write_5m,
            row.cache_write_1h,
            row.output,
            row.reasoning
        ),
        (0, 0, 0, 0, 0, 0)
    );
    assert!(
        row.turn_id.is_none()
            && row.request_id.is_none()
            && row.dispatch_id.is_none()
            && row.reported_cost_nano.is_none()
    );
}

#[test]
fn r1381_increments_exclusive_channels_and_never_adds_the_last_sample_twice() {
    let mut c = Cursor::default();
    let first = [100, 40, 10, 25, 5];
    let d = [40, 12, 8, 5, 4];
    assert_eq!(flat(&mut c, first, Some(first))[0].non_cached_input, 50);
    let next = [140, 52, 18, 30, 9];
    let rows = flat(&mut c, next, Some(d));
    assert_eq!(rows.len(), 1);
    let x = &rows[0];
    assert_eq!(
        (
            x.non_cached_input,
            x.cache_read,
            x.cache_write_5m,
            x.output,
            x.reasoning
        ),
        (20, 12, 8, 5, 4)
    );
    let mut c: Cursor = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert!(flat(&mut c, next, Some(d)).is_empty());
    assert!(flat(&mut c, next, None).is_empty());
    assert!(flat(&mut c, next, Some([0; 5])).is_empty());
    gap(
        &flat(&mut c, next, Some(first))[0],
        "ambiguous",
        "cumulative_last_mismatch",
    );
}

#[test]
fn r1381_negative_cached_written_reasoning_and_exclusive_input_deltas_are_evidence_only() {
    for next in [
        [99, 40, 20, 31, 6],
        [130, 39, 20, 31, 6],
        [150, 40, 19, 31, 6],
        [101, 42, 20, 31, 6],
        [150, 40, 20, 29, 6],
        [150, 40, 20, 31, 4],
        [150, 40, 20, 31, 7],
    ] {
        let mut c = Cursor::default();
        flat(&mut c, [100, 40, 20, 30, 5], None);
        gap(
            &flat(&mut c, next, None)[0],
            "ambiguous",
            "cumulative_reset",
        );
        let mut recovery = next;
        recovery[0] += 10;
        let row = &flat(&mut c, recovery, None)[0];
        assert_eq!(
            (
                row.non_cached_input,
                row.cache_read,
                row.cache_write_5m,
                row.output
            ),
            (10, 0, 0, 0)
        );
        assert_eq!(row.usage_quality, "confirmed");
    }
}

#[test]
fn r1381_mismatched_last_is_not_a_charge_even_if_the_sum_matches() {
    let mut c = Cursor::default();
    flat(&mut c, [100, 40, 10, 25, 5], None);
    let total = [140, 52, 18, 30, 9];
    gap(
        &flat(&mut c, total, Some([40, 8, 12, 5, 4]))[0],
        "ambiguous",
        "cumulative_last_mismatch",
    );
    assert_eq!(
        flat(&mut c, [145, 52, 18, 30, 9], None)[0].non_cached_input,
        5
    );
    gap(
        &flat(&mut c, [150, 52, 18, 31, 9], Some([160, 52, 18, 30, 9]))[0],
        "ambiguous",
        "cumulative_last_exceeds_total",
    );
}

#[test]
fn r1381_rotation_session_changes_and_uncertain_origins_mark_unallocated_baselines() {
    let mut c = Cursor::default();
    let total = [90, 42, 10, 20, 3];
    gap(
        &flat(&mut c, total, Some([15, 4, 3, 10, 2]))[0],
        "unallocated",
        "cumulative_baseline",
    );
    assert_eq!(
        flat(&mut c, [100, 42, 10, 21, 4], None)[0].non_cached_input,
        10
    );
    let sample = Sample {
        account: "acct",
        file: "file",
        generation: 2,
        line_no: 1,
        fallback_ts: 10,
    };
    let mut c = Cursor::default();
    let row = &sample.flat(&mut c, &record(total, None)).unwrap()[0];
    gap(row, "unallocated", "cumulative_baseline");
    assert_eq!(row.record_key, "codex-cum:acct:file:g2:1");
    c.counter_session = Some("other".into());
    gap(
        &flat(&mut c, total, None)[0],
        "unallocated",
        "cumulative_baseline",
    );
    c.interrupted = true;
    gap(
        &flat(&mut c, total, None)[0],
        "unallocated",
        "cumulative_baseline",
    );
}

#[test]
fn r1381_legacy_cursor_cannot_charge_an_unverified_first_difference() {
    let mut c: Cursor =
        serde_json::from_value(json!({"last_input":80,"last_cached":35,"last_output":15,
        "last_reasoning":5,"initialized":true,"line_no":3}))
        .unwrap();
    gap(
        &flat(&mut c, [90, 35, 5, 20, 6], None)[0],
        "unallocated",
        "cumulative_baseline",
    );
    let row = &flat(&mut c, [100, 35, 10, 23, 8], None)[0];
    assert_eq!(
        (
            row.non_cached_input,
            row.cache_write_5m,
            row.output,
            row.reasoning
        ),
        (5, 5, 3, 2)
    );
}

#[test]
fn r1381_missing_and_malformed_fields_do_not_install_a_forged_boundary() {
    let sample = Sample {
        account: "acct",
        file: "file",
        generation: 1,
        line_no: 1,
        fallback_ts: 100,
    };
    let clean = record([100, 40, 10, 25, 5], None);
    let mut c = Cursor::default();
    for (pointer, bad) in [
        ("/info/total_token_usage/cached_input_tokens", json!(110)),
        ("/info/total_token_usage/output_tokens", json!(-1)),
        ("/info/total_token_usage/input_tokens", json!(null)),
        ("/info/last_token_usage", json!({"input_tokens":0})),
        ("/info", json!({"last_token_usage":{}})),
        ("/session_id", json!("bad : session")),
        ("/model", json!(false)),
    ] {
        let mut sample_row = clean.clone();
        *sample_row.pointer_mut(pointer).unwrap() = bad;
        assert!(sample.flat(&mut c, &sample_row).is_none(), "{pointer}");
        assert!(!c.initialized);
    }
    assert!(
        sample
            .flat(&mut c, &json!({"info":null}))
            .unwrap()
            .is_empty()
    );
    assert!(flat(&mut c, [0; 5], None).is_empty());
    assert!(c.initialized);
}

fn ingest(cur: &mut Cursor, row: Value) -> Option<Vec<CanonicalUsageInput>> {
    crate::orchestration::usage_scanner::parse_codex_jsonl_entry(
        &row, "acct", "file", 1, 12, cur, 123,
    )
}

fn nested(total: [u64; 5], last: Option<[u64; 5]>) -> Value {
    let info = record(total, last)["info"].clone();
    json!({"timestamp":"2026-01-01T00:00:00Z","type":"event_msg","payload":{"type":"token_count","info":info}})
}

fn prepared() -> Cursor {
    let mut c = Cursor::default();
    ingest(
        &mut c,
        json!({"type":"session_meta","payload":{"id":"thread"}}),
    )
    .unwrap();
    ingest(
        &mut c,
        json!({"type":"turn_context","payload":{"turn_id":"A","model":"gpt-5-codex"}}),
    )
    .unwrap();
    c
}

#[test]
fn r1391_codex_event_requires_original_thread_and_turn_without_forked_or_copied_input() {
    let total = [100, 40, 20, 10, 5];
    let mut c = Cursor::default();
    assert!(ingest(&mut c, nested(total, Some(total))).is_none());
    ingest(
        &mut c,
        json!({"type":"session_meta","payload":{"id":"thread","forked_from_id":"parent"}}),
    )
    .unwrap();
    ingest(
        &mut c,
        json!({"type":"turn_context","payload":{"turn_id":"A","model":"gpt-5-codex"}}),
    )
    .unwrap();
    assert!(
        ingest(&mut c, nested(total, Some(total)))
            .unwrap()
            .is_empty()
    );
    assert!(!c.initialized);
    let mut c = prepared();
    let mut copy = nested(total, Some(total));
    copy["payload"]["copied_from_fork"] = json!(true);
    assert!(ingest(&mut c, copy).unwrap().is_empty());
    assert!(!c.initialized);
    gap(
        &ingest(&mut c, nested(total, Some(total))).unwrap()[0],
        "unallocated",
        "cumulative_baseline",
    );
}

#[test]
fn r1391_codex_event_keeps_a_nonbillable_turn_and_resumes_only_new_increments() {
    let total = [100, 40, 20, 10, 5];
    let mut c = prepared();
    let row = &ingest(&mut c, nested(total, Some(total))).unwrap()[0];
    assert_eq!(
        row.record_key,
        "codex-event:acct:file:g1:00000000000000000012"
    );
    assert_eq!(row.usage_quality, "snapshot");
    assert_eq!(row.session_id, "thread");
    assert_eq!(row.turn_id.as_deref(), Some("A"));
    assert_eq!(row.model, "gpt-5-codex");
    assert!(row.request_id.is_none() && row.dispatch_id.is_none());
    assert_eq!(row.observed_at_ms, 1_767_225_600_000);
    assert_eq!(
        (
            row.non_cached_input,
            row.cache_read,
            row.cache_write_5m,
            row.output,
            row.reasoning
        ),
        (40, 40, 20, 10, 5)
    );
    let mut c: Cursor = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert!(
        ingest(&mut c, nested(total, Some(total)))
            .unwrap()
            .is_empty()
    );
    ingest(
        &mut c,
        json!({"type":"turn_context","payload":{"turn_id":"B","model":"new-model"}}),
    )
    .unwrap();
    let row = &ingest(
        &mut c,
        nested([120, 52, 22, 15, 7], Some([20, 12, 2, 5, 2])),
    )
    .unwrap()[0];
    assert_eq!(row.turn_id.as_deref(), Some("B"));
    assert_eq!(row.model, "new-model");
    assert_eq!(
        (
            row.non_cached_input,
            row.cache_read,
            row.cache_write_5m,
            row.output
        ),
        (6, 12, 2, 5)
    );
}

#[test]
fn r1391_invalid_or_missing_context_and_zero_information_updates_cannot_invent_a_charge() {
    let total = [100, 40, 20, 10, 5];
    let mut c = prepared();
    let rates =
        json!({"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{}}});
    assert!(ingest(&mut c, rates).unwrap().is_empty());
    assert!(!c.initialized);
    gap(
        &ingest(&mut c, nested(total, None)).unwrap()[0],
        "unallocated",
        "cumulative_baseline",
    );
    for field in ["thread_id", "turn_id", "model"] {
        let mut invalid = nested(total, Some(total));
        invalid["payload"][field] = json!("other");
        assert!(ingest(&mut c, invalid).is_none());
    }
    let mut wrong_time = nested(total, Some(total));
    wrong_time["timestamp"] = json!("missing-timezone");
    assert!(ingest(&mut c, wrong_time).is_none());
    c.damaged_input();
    assert!(ingest(&mut c, nested(total, Some(total))).is_none());
    let guardian = json!({"type":"event_msg","payload":{"type":"raw_response_completed",
        "response_id":"guard","guardian":{},"token_usage":{"input_tokens":200,"output_tokens":40}}});
    assert!(ingest(&mut c, guardian).unwrap().is_empty());
}
