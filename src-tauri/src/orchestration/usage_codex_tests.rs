use super::*;
use serde_json::json;

fn sample() -> Value {
    json!({
        "timestamp":"2026-01-01T01:00:00.125+01:00",
        "type":"token_usage_record",
        "payload":{
            "thread_id":"thread-1", "turn_id":"turn-1", "response_id":"resp_1",
            "session_id":"process-9", "root_turn_id":"parent", "model":"gpt-5-codex",
            "usage":{"input_tokens":100, "cached_input_tokens":40, "cache_write_input_tokens":60,
                "output_tokens":10, "reasoning_output_tokens":5, "total_tokens":110},
            "turn_token_usage":{"input_tokens":180, "output_tokens":30},
            "thread_token_usage":{"input_tokens":600, "output_tokens":90}
        }
    })
}

#[test]
fn r1371_rollout_counts_one_response_and_ignores_both_running_totals() {
    let rows = History::default().ingest(&sample(), "acct").unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.record_key, "codex:acct:thread-1:resp_1");
    assert_eq!(row.session_id, "thread-1");
    assert_eq!(row.turn_id.as_deref(), Some("turn-1"));
    assert_eq!(row.request_id.as_deref(), Some("resp_1"));
    assert_eq!(row.model, "gpt-5-codex");
    assert_eq!(row.observed_at_ms, 1_767_225_600_125);
    assert_eq!(
        (
            row.non_cached_input,
            row.cache_read,
            row.cache_write_5m,
            row.cache_write_1h
        ),
        (0, 40, 60, 0)
    );
    assert_eq!((row.output, row.reasoning), (10, 5));
    assert_eq!(row.usage_quality, "confirmed");
    assert!(row.dispatch_id.is_none());
}

#[test]
fn r1371_live_channels_match_rollouts_and_keep_read_write_and_reasoning_distinct() {
    let live = json!({"inputTokens":100,"cachedInputTokens":40,"cacheWriteInputTokens":60,
        "outputTokens":10,"reasoningOutputTokens":5,"totalTokens":110});
    assert_eq!(
        Channels::parse(&live),
        Channels::parse(&sample()["payload"]["usage"])
    );
    let flat = json!({"response_id":"resp_1","turn_id":"turn-1","usage":live});
    assert_eq!(
        explicit(&flat, "acct", "thread-1", "gpt-5-codex", 1_767_225_600_125).unwrap(),
        History::default().ingest(&sample(), "acct").unwrap()[0]
    );
    assert_eq!(
        Channels::parse(&json!({"inputTokens":22,"outputTokens":5})),
        Some(Channels {
            input: 22,
            output: 5,
            ..Default::default()
        })
    );
}

#[test]
fn r1371_rejects_contradictory_totals_out_of_range_and_partial_fees() {
    for (key, value) in [
        ("input_tokens", json!(99)),
        ("inputTokens", json!(101)),
        ("cached_input_tokens", json!(-1)),
        ("cache_write_input_tokens", json!(60.1)),
        ("cacheWriteInputTokens", json!(null)),
        ("input_tokens", json!(i64::MAX)),
        ("output_tokens", json!(u64::MAX)),
        ("output_tokens", json!("10")),
        ("reasoning_output_tokens", json!(11)),
        ("total_tokens", json!(115)),
        ("totalTokens", json!(101)),
    ] {
        let mut line = sample();
        line["payload"]["usage"][key] = value;
        assert!(History::default().ingest(&line, "acct").is_none(), "{key}");
    }
    for key in ["input_tokens", "output_tokens"] {
        let mut line = sample();
        line["payload"]["usage"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(History::default().ingest(&line, "acct").is_none());
    }
}

#[test]
fn r1371_turn_context_round_trips_only_identity_and_never_guesses_a_wrong_model() {
    let mut h = History::default();
    let header = json!({"type":"session_meta","payload":{"id":"thread-1","instructions":"secret"}});
    let context = json!({"type":"turn_context","payload":{
        "model":"provider/series:1", "turn_id":"turn-1","cwd":"/secret","tools":[{"name":"private"}]
    }});
    assert!(h.ingest(&header, "acct").unwrap().is_empty());
    assert!(h.ingest(&context, "acct").unwrap().is_empty());
    let saved = serde_json::to_string(&h).unwrap();
    for raw in ["secret", "private", "tools", "cwd", "instructions"] {
        assert!(!saved.contains(raw));
    }
    let mut h: History = serde_json::from_str(&saved).unwrap();
    let mut row = sample();
    row["payload"]["model"] = Value::Null;
    assert_eq!(
        h.ingest(&row, "acct").unwrap()[0].model,
        "provider/series:1"
    );
    row["payload"]["turn_id"] = json!("different");
    assert!(h.ingest(&row, "acct").is_none());
    row["payload"]["turn_id"] = json!("turn-1");
    assert!(
        h.ingest(&json!({"type":"turn_context","payload":null}), "acct")
            .is_none()
    );
    assert!(h.ingest(&row, "acct").is_none());
    assert!(h.ingest(&context, "acct").is_some());
    assert!(
        h.ingest(
            &json!({"type":"session_meta","payload":{"id":"bad/secret"}}),
            "acct"
        )
        .is_none()
    );
    assert!(h.ingest(&sample(), "acct").is_none());
    assert!(h.ingest(&header, "acct").is_some());
    assert!(h.ingest(&row, "acct").is_none());
    assert_eq!(h.ingest(&sample(), "acct").unwrap().len(), 1);
}

#[test]
fn r1371_suppresses_fork_copies_without_losing_own_responses() {
    let mut h = History::default();
    let mut header = json!({"type":"session_meta","payload":{"id":"child"}});
    h.ingest(&header, "acct").unwrap();
    assert!(h.ingest(&sample(), "acct").is_none());
    header["payload"]["forked_from_id"] = json!("thread-1");
    h.ingest(&header, "acct").unwrap();
    assert!(h.ingest(&sample(), "acct").unwrap().is_empty());
    let mut row = sample();
    row["payload"]["thread_id"] = json!("child");
    assert_eq!(h.ingest(&row, "acct").unwrap()[0].session_id, "child");
    row["payload"]["copied_from_fork"] = json!(true);
    assert!(h.ingest(&row, "acct").unwrap().is_empty());
    row["payload"]["copied_from_fork"] = json!("false");
    assert!(h.ingest(&row, "acct").is_none());
    header["payload"]["forked_from_id"] = json!("child");
    assert!(h.ingest(&header, "acct").is_none());
}

#[test]
fn r1371_rejects_bad_timestamp_and_unsafe_or_absent_correlation_ids() {
    for key in ["thread_id", "turn_id", "response_id", "model"] {
        for value in [
            json!(null),
            json!(""),
            json!("bad\nname"),
            json!("/path with spaces"),
            json!("a".repeat(257)),
        ] {
            let mut row = sample();
            row["payload"][key] = value;
            assert!(History::default().ingest(&row, "acct").is_none(), "{key}");
        }
    }
    for bad in [
        "2026-01-01",
        "2026-01-01T00:00:00",
        "invalid",
        "1960-01-01T00:00:00Z",
    ] {
        let mut row = sample();
        row["timestamp"] = json!(bad);
        assert!(History::default().ingest(&row, "acct").is_none());
    }
}
