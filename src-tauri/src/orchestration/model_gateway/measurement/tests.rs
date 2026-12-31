use super::*;

fn claude() -> Capture {
    let mut c = Capture::default();
    c.observe("message_start",r#"{"type":"message_start","message":{"id":"m1","usage":{"input_tokens":25,"cache_creation_input_tokens":10,"cache_read_input_tokens":45,"output_tokens":1}}}"#).unwrap();
    c
}

fn delta(c: &mut Capture, change: Value) -> Result<()> {
    c.observe(
        "message_delta",
        &json!({"type":"message_delta","usage":change}).to_string(),
    )
}

#[test]
fn r406_messages_read_and_write_are_input_and_stream_counts_are_cumulative() {
    let mut c = claude();
    delta(&mut c, json!({"output_tokens":13})).unwrap();
    delta(&mut c, json!({"output_tokens":15})).unwrap();
    let result = c.finish().unwrap();
    assert_eq!(
        result.counts,
        Some(Counts {
            input: 80,
            output: 15,
            cache_read: Some(45),
            cache_write: Some(10),
            reasoning: None
        })
    );
    let raw=br#"{"id":"m1","usage":{"input_tokens":25,"output_tokens":15,"cache_creation_input_tokens":10,"cache_read_input_tokens":45}}"#;
    let single = Reading::single(raw).unwrap();
    assert_eq!(single.response, result.response);
    assert_eq!(single.counts, result.counts);
    assert_ne!(result.response, response("codex", "m1").unwrap());
}

#[test]
fn r406_missing_final_usage_never_promotes_an_initial_or_zero_sample() {
    assert_eq!(claude().finish().unwrap().counts, None);
    assert_eq!(Reading::single(br#"{"id":"msg"}"#).unwrap().counts, None);
    let v = Reading::single(br#"{"id":"x","usage":{"input_tokens":0,"output_tokens":0}}"#).unwrap();
    assert_eq!(v.counts, Some(Counts::default()));
    assert!(Reading::single(br#"{"id":"x","usage":{"input_tokens":7}}"#).is_err());
    assert!(Capture::default().finish().is_err());
}

#[test]
fn r406_rejects_counter_rollback_overflow_malformed_and_duplicate_input_fields() {
    for change in [
        json!({"output_tokens":0}),
        json!({"input_tokens":23}),
        json!({"cache_read_input_tokens":20}),
        json!({"cache_creation_input_tokens":9}),
        json!({"output_tokens":-1}),
        json!({"input_tokens":"3"}),
        json!({"output_tokens":0.5}),
        json!({"output_tokens":4294967296u64}),
        json!({"output_tokens_details":{"reasoning_tokens":4}}),
    ] {
        assert!(delta(&mut claude(), change).is_err());
    }
    for bad in [
        r#"{"id":"x","usage":{"input_tokens":4294967295,"output_tokens":15,"cache_read_input_tokens":1}}"#,
        r#"{"id":"x","usage":{"input_tokens":2,"output_tokens":15,"output_tokens":1}}"#,
        r#"{"id":"x","usage":null,"usage":{"input_tokens":2,"output_tokens":15}}"#,
        r#"{"id":"x","id":"y"}"#,
        r#"{"id":"\n"}"#,
    ] {
        assert!(Reading::single(bad.as_bytes()).is_err());
    }
    assert!(
        claude()
            .observe(
                "message_delta",
                r#"{"type":"message_delta","usage":{"output_tokens":1,"output_tokens":10}}"#
            )
            .is_err()
    );
}

fn codex(usage: Value) -> Result<Reading> {
    let mut c = Capture::default();
    c.observe(
        "response.completed",
        &json!({"type":"response.completed","response":{"id":"resp_1","usage":usage}}).to_string(),
    )?;
    c.finish()
}

#[test]
fn r406_responses_only_count_cache_and_reasoning_inside_their_original_totals() {
    let report = json!({"input_tokens":75,"output_tokens":1186,"total_tokens":1261,
         "input_tokens_details":{"cached_tokens":34},"output_tokens_details":{"reasoning_tokens":1024}});
    assert_eq!(
        codex(report.clone()).unwrap().counts,
        Some(Counts {
            input: 75,
            output: 1186,
            cache_read: Some(34),
            cache_write: None,
            reasoning: Some(1024)
        })
    );
    assert_eq!(codex(Value::Null).unwrap().counts, None);
    for (field, bad) in [
        ("total_tokens", json!(2319)),
        ("input_tokens_details", json!({"cached_tokens":76})),
        ("output_tokens_details", json!({"reasoning_tokens":1187})),
        ("input_tokens", json!(-1)),
        ("cache_creation_input_tokens", json!(0)),
        ("output_tokens", json!(1.1)),
        ("total_tokens", Value::Null),
    ] {
        let mut sample = report.clone();
        sample[field] = bad;
        assert!(codex(sample).is_err(), "{field}");
    }
}

#[test]
fn r981_responses_keep_cache_lifetimes_inside_the_measured_input_without_imputing_zeros() {
    for (input, writes, split) in [
        (json!({"cached_tokens":40}), None, None),
        (
            json!({"cached_tokens":40,"cache_write_tokens":0}),
            Some(0),
            None,
        ),
        (
            json!({"cached_tokens":40,"cache_write_tokens":60}),
            Some(60),
            None,
        ),
        (
            json!({"cached_tokens":40,"cache_write_tokens":60,
            "cache_write_tokens_details":{"ttl_30m_tokens":50,"ttl_12h_tokens":10}}),
            Some(60),
            Some((50, 10)),
        ),
        (
            json!({"cached_tokens":40,"cache_write_tokens":0,
            "cache_write_tokens_details":{"ttl_30m_tokens":0,"ttl_12h_tokens":0}}),
            Some(0),
            Some((0, 0)),
        ),
    ] {
        let reading = codex(json!({"input_tokens":100,"input_tokens_details":input,
            "output_tokens":5,"total_tokens":105,"output_tokens_details":{"reasoning_tokens":4}}))
        .unwrap();
        let measured = reading.counts.unwrap();
        assert_eq!(measured.input, 100);
        assert_eq!(measured.output, 5);
        assert_eq!(measured.cache_read, Some(40));
        assert_eq!(measured.cache_write, writes);
        assert_eq!(measured.reasoning, Some(4));
        assert_eq!(
            reading.writes.map(|v| (v.ttl_30m_tokens, v.ttl_12h_tokens)),
            split
        );
    }
}

#[test]
fn r981_responses_reject_cache_overflow_misplaced_detail_and_ambiguous_lifetimes() {
    for input in [
        json!({"cache_write_tokens":null}),
        json!({"cache_write_tokens":-1}),
        json!({"cache_write_tokens":"90"}),
        json!({"cache_write_tokens":6.2}),
        json!({"cached_tokens":80,"cache_write_tokens":21}),
        json!({"cached_tokens":4294967295u32,"cache_write_tokens":1}),
        json!({"cache_write_tokens_details":{"ttl_30m_tokens":0,"ttl_12h_tokens":0}}),
        json!({"cache_write_tokens":0,"cache_write_tokens_details":null}),
        json!({"cache_write_tokens":10,"cache_write_tokens_details":{"ttl_30m_tokens":10}}),
        json!({"cache_write_tokens":10,"cache_write_tokens_details":{"ttl_30m_tokens":10,"ttl_12h_tokens":1}}),
        json!({"cache_write_tokens":10,"cache_write_tokens_details":{"ttl_30m_tokens":4294967295u32,"ttl_12h_tokens":11}}),
        json!({"cache_write_tokens":10,"cache_write_tokens_details":{"ttl_30m_tokens":10,"ttl_12h_tokens":0,"other":1}}),
    ] {
        for side in ["input_tokens_details", "output_tokens_details"] {
            let mut report = json!({"input_tokens":100,"output_tokens":5,"total_tokens":105});
            report[side] = input.clone();
            assert!(codex(report).is_err(), "{side} {input}");
        }
    }
    for duplicate in [
        r#"{"cache_write_tokens":1,"cache_write_tokens":2}"#,
        r#"{"cache_write_tokens":2,"cache_write_tokens_details":{"ttl_30m_tokens":1,"ttl_30m_tokens":2,"ttl_12h_tokens":0}}"#,
    ] {
        let frame = r#"{"type":"response.completed","response":{"id":"resp_1","usage":{"input_tokens":12,"input_tokens_details":EVIDENCE,"output_tokens":2,"total_tokens":14}}}"#;
        assert!(
            Capture::default()
                .observe("response.completed", &frame.replace("EVIDENCE", duplicate))
                .is_err()
        );
    }
}

fn creation(short: u32, long: u32) -> Value {
    json!({"ephemeral_5m_input_tokens":short,"ephemeral_1h_input_tokens":long})
}

fn split_start() -> Capture {
    let mut capture = Capture::default();
    capture
        .observe(
            "message_start",
            &json!({"type":"message_start","message":{"id":"m1",
        "usage":{"input_tokens":25,"cache_creation_input_tokens":10,
        "cache_creation":creation(7,3),"cache_read_input_tokens":45,"output_tokens":1}}})
            .to_string(),
        )
        .unwrap();
    capture
}

#[test]
fn r1221_claude_single_and_stream_keep_both_lifetimes_inside_the_once_counted_total() {
    for (short, long) in [(7, 3), (8, 3), (7, 4)] {
        let mut c = split_start();
        let detail = creation(short, long);
        let change = json!({"cache_creation_input_tokens":short+long,"cache_creation":detail,"output_tokens":11});
        delta(&mut c, change.clone()).unwrap();
        delta(&mut c, change).unwrap();
        delta(&mut c, json!({"output_tokens":15})).unwrap();
        let stream = c.finish().unwrap();
        let value = json!({"id":"m1","usage":{"input_tokens":25,"cache_creation_input_tokens":short+long,
            "cache_creation":detail,"cache_read_input_tokens":45,"output_tokens":15}});
        let single = Reading::single(&serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(stream.response, single.response);
        assert_eq!(stream.counts, single.counts);
        assert_eq!(stream.counts.unwrap().input, 70 + short + long);
        assert_eq!(stream.creation, single.creation);
        assert_eq!(
            stream.creation,
            Some(Creation {
                ephemeral_5m_input_tokens: short,
                ephemeral_1h_input_tokens: long,
            })
        );
        assert!(stream.writes.is_none());
    }
}

#[test]
fn r1221_claude_preserves_missing_lifetimes_across_larger_totals_and_initial_samples() {
    let sample = split_start().finish().unwrap();
    assert!(sample.counts.is_none() && sample.creation.is_none());
    let mut changed = split_start();
    delta(
        &mut changed,
        json!({"cache_creation_input_tokens":14,"output_tokens":12}),
    )
    .unwrap();
    let usage = changed.finish().unwrap();
    assert_eq!(usage.counts.unwrap().cache_write, Some(14));
    assert!(usage.creation.is_none());
    let mut resumed = split_start();
    delta(
        &mut resumed,
        json!({"cache_creation_input_tokens":14,"output_tokens":12}),
    )
    .unwrap();
    delta(
        &mut resumed,
        json!({"cache_creation_input_tokens":14,"cache_creation":creation(9,5),"output_tokens":12}),
    )
    .unwrap();
    assert_eq!(
        resumed
            .finish()
            .unwrap()
            .creation
            .unwrap()
            .ephemeral_1h_input_tokens,
        5
    );
    let mut unknown = claude();
    delta(
        &mut unknown,
        json!({"cache_creation":null,"output_tokens":2}),
    )
    .unwrap();
    assert!(unknown.finish().unwrap().creation.is_none());
}

#[test]
fn r1221_claude_invalid_mixed_or_rolled_back_splits_cannot_replace_a_valid_sample() {
    for invalid in [
        json!({"cache_creation":creation(7,3)}),
        json!({"cache_creation_input_tokens":10,"cache_creation":creation(7,4)}),
        json!({"cache_creation_input_tokens":11,"cache_creation":creation(6,5)}),
        json!({"cache_creation_input_tokens":11,"cache_creation":creation(9,2)}),
        json!({"cache_creation_input_tokens":11,"cache_creation":{"ephemeral_1h_input_tokens":11}}),
        json!({"cache_creation_input_tokens":11,"cache_creation":{"ephemeral_1h_input_tokens":11,
            "ephemeral_5m_input_tokens":0,"extra":0}}),
        json!({"cache_creation_input_tokens":u32::MAX,"cache_creation":creation(u32::MAX,1)}),
    ] {
        assert!(delta(&mut split_start(), invalid).is_err());
    }
    let mut changed = split_start();
    delta(
        &mut changed,
        json!({"cache_creation_input_tokens":14,"output_tokens":12}),
    )
    .unwrap();
    assert!(
        delta(
            &mut changed,
            json!({"cache_creation_input_tokens":14,"cache_creation":creation(12,2)})
        )
        .is_err()
    );
    for invalid in [
        br#"{"id":"m","usage":{"input_tokens":2,"output_tokens":1,"cache_creation_input_tokens":3,
             "cache_creation":{"ephemeral_5m_input_tokens":0,"ephemeral_5m_input_tokens":3,"ephemeral_1h_input_tokens":0}}}"#.as_slice(),
        br#"{"id":"m","usage":{"input_tokens":2,"output_tokens":1,"cache_creation_input_tokens":3,
             "cache_creation":null,"cache_creation":{"ephemeral_5m_input_tokens":3,"ephemeral_1h_input_tokens":0}}}"#,
        br#"{"id":"m","usage":{"input_tokens":2,"output_tokens":1,"cache_creation_input_tokens":4,
             "cache_creation":{"ephemeral_5m_input_tokens":3,"ephemeral_1h_input_tokens":0}}}"#,
    ] {
        assert!(Reading::single(invalid).is_err());
    }
    assert!(codex(json!({"input_tokens":10,"output_tokens":4,"total_tokens":14,"cache_creation":creation(1,2)})).is_err());
}

#[test]
fn r1331_messages_thinking_is_already_inclusive_in_output_and_not_an_added_charge() {
    for n in [0, 1, 11] {
        let response = json!({"id":"m1","usage":{"input_tokens":10,"output_tokens":11,
            "service_tier":"priority","speed":"fast","output_tokens_details":{"thinking_tokens":n}}});
        let reading = Reading::single(response.to_string().as_bytes()).unwrap();
        let counts = reading.counts.unwrap();
        assert_eq!(
            (counts.input, counts.output, counts.reasoning),
            (10, 11, Some(n))
        );
    }
}

#[test]
fn r1331_only_the_issued_messages_tier_speed_and_checked_thinking_details_survive() {
    for (tier, code) in [("standard", 1), ("priority", 2), ("batch", 3)] {
        for (speed, mode) in [("standard", 1), ("fast", 2)] {
            let usage = json!({"input_tokens":25,"output_tokens":3,"service_tier":tier,"speed":speed,
                "output_tokens_details":{"thinking_tokens":1}});
            let start = json!({"type":"message_start","message":{"id":"m1","usage":usage}});
            let mut c = Capture::default();
            c.observe("message_start", &start.to_string()).unwrap();
            delta(
                &mut c,
                json!({"output_tokens":8,"output_tokens_details":{"thinking_tokens":4}}),
            )
            .unwrap();
            let r = c.finish().unwrap();
            assert_eq!(r.tier.unwrap() as u8, code);
            assert_eq!(r.speed.unwrap() as u8, mode);
            assert_eq!(r.counts.unwrap().reasoning, Some(4));
        }
    }
    let r = Reading::single(
        br#"{"id":"m1","usage":{"input_tokens":3,"output_tokens":2,
        "service_tier":null,"speed":null,"output_tokens_details":null}}"#,
    )
    .unwrap();
    assert!(r.tier.is_none() && r.speed.is_none());
    assert_eq!(r.counts.unwrap().reasoning, None);
}

#[test]
fn r1331_output_growth_drops_incomplete_thinking_details_but_keeps_the_prior_lower_bound() {
    for (n, expected) in [(7, Some(5)), (8, None)] {
        let mut c = claude();
        delta(
            &mut c,
            json!({"output_tokens":7,"output_tokens_details":{"thinking_tokens":5}}),
        )
        .unwrap();
        delta(&mut c, json!({"output_tokens":n})).unwrap();
        assert_eq!(c.finish().unwrap().counts.unwrap().reasoning, expected);
    }
    let mut c = claude();
    delta(
        &mut c,
        json!({"output_tokens":7,"output_tokens_details":{"thinking_tokens":5}}),
    )
    .unwrap();
    delta(&mut c, json!({"output_tokens":8})).unwrap();
    assert!(
        delta(
            &mut c,
            json!({"output_tokens":9,"output_tokens_details":{"thinking_tokens":4}})
        )
        .is_err()
    );
    let mut c = Capture::default();
    c.observe("message_start",r#"{"type":"message_start","message":{"id":"m1","usage":{"input_tokens":2,"output_tokens":1,"speed":"fast","service_tier":"priority","output_tokens_details":{"thinking_tokens":1}}}}"#).unwrap();
    let r = c.finish().unwrap();
    assert!(r.counts.is_none() && r.speed.is_none() && r.tier.is_none());
}

#[test]
fn r1331_messages_reject_wrong_provider_details_duplicate_counters_and_delta_reclassification() {
    for bad in [
        r#""service_tier":"auto""#,
        r#""service_tier":"batch","service_tier":"priority""#,
        r#""speed":"flex""#,
        r#""speed":"standard","speed":"fast""#,
        r#""output_tokens_details":{"thinking_tokens":3,"thinking_tokens":4}"#,
        r#""output_tokens_details":{"thinking_tokens":2,"reasoning_tokens":1}"#,
        r#""output_tokens_details":{"thinking_tokens":9}"#,
        r#""output_tokens_details":{"thinking_tokens":-1}"#,
        r#""output_tokens_details":{"thinking_tokens":null}"#,
        r#""output_tokens_details":{"thinking_tokens":3.5}"#,
        r#""output_tokens_details":{}"#,
    ] {
        let bytes =
            format!(r#"{{"id":"m1","usage":{{"input_tokens":25,"output_tokens":8,{bad}}}}}"#);
        assert!(Reading::single(bytes.as_bytes()).is_err(), "{bad}");
    }
    for change in [
        json!({"service_tier":"priority"}),
        json!({"speed":"fast"}),
        json!({"output_tokens_details":{"thinking_tokens":0}}),
    ] {
        assert!(delta(&mut claude(), change).is_err());
    }
    for key in ["input_tokens_details", "output_tokens_details"] {
        assert!(
            codex(json!({"input_tokens":4,"output_tokens":2,"total_tokens":6,
            (key):{"thinking_tokens":1}}))
            .is_err()
        );
    }
}

fn response_tier_result(fields: &str) -> Result<Reading> {
    let mut capture = Capture::default();
    let raw = r#"{"type":"response.completed","response":{"id":"resp_tier",
        "usage":{"input_tokens":20,"output_tokens":3,"total_tokens":23},FIELDS}}"#;
    capture.observe("response.completed", &raw.replace("FIELDS", fields))?;
    capture.finish()
}

#[test]
fn r1451_invalid_or_duplicate_response_tiers_do_not_hide_in_ignored_metadata() {
    for field in [
        r#""service_tier":"priority","service_tier":"default""#,
        r#""service_tier":null,"service_tier":"scale""#,
        r#""service_tier":"Priority""#,
        r#""service_tier":"default ""#,
        r#""service_tier":1"#,
        r#""service_tier":{"default":true}"#,
        r#""service_tier":{"priority":null}"#,
        r#""service_tier":"not-a-reviewed-service""#,
    ] {
        assert!(response_tier_result(field).is_err(), "{field}");
    }
}

#[test]
fn r1451_only_measured_final_responses_preserve_the_exact_observed_tier() {
    for (index, tier) in [
        "default",
        "flex",
        "scale",
        "priority",
        "fast",
        "ultrafast",
        "auto",
    ]
    .iter()
    .enumerate()
    {
        let reading = response_tier_result(&format!(r#""service_tier":"{tier}""#)).unwrap();
        assert_eq!(reading.response_tier.unwrap() as usize, index + 1);
        assert_eq!(reading.counts.unwrap().input, 20);
        assert!(reading.tier.is_none());
    }
    assert!(
        response_tier_result(r#""service_tier":null"#)
            .unwrap()
            .response_tier
            .is_none()
    );
    let mut capture = Capture::default();
    capture
        .observe(
            "response.created",
            r#"{"type":"response.created","response":{"id":"resp_1","service_tier":"priority"}}"#,
        )
        .unwrap();
    capture
        .observe(
            "response.completed",
            r#"{"type":"response.completed","response":{"id":"resp_1","service_tier":"default"}}"#,
        )
        .unwrap();
    let reading = capture.finish().unwrap();
    assert!(reading.counts.is_none());
    assert!(reading.response_tier.is_none());
    assert!(Reading::single(br#"{"id":"msg","service_tier":"default","usage":{"input_tokens":1,"output_tokens":0}}"#).is_err());
}

#[test]
fn r1451_buffered_service_cannot_be_reattached_or_moved_to_another_response() {
    let tier = Some(ResponseTier::Priority);
    let sample = || response_tier_result(r#""service_tier":null"#).unwrap();
    assert!(sample().with_buffered_tier("resp_another", tier).is_err());
    let reviewed = sample().with_buffered_tier("resp_tier", tier).unwrap();
    assert_eq!(reviewed.response_tier, tier);
    assert!(
        reviewed
            .with_buffered_tier("resp_tier", Some(ResponseTier::Default))
            .is_err()
    );
    let claude =
        Reading::single(br#"{"id":"resp_tier","usage":{"input_tokens":1,"output_tokens":0}}"#)
            .unwrap();
    assert!(claude.with_buffered_tier("resp_tier", tier).is_err());
}
