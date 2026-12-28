use super::calendar::Window;
use super::{CanonicalUsageInput, OrchestrationStore};
use jiff::Timestamp;
use serde_json::{Value, json};

fn ms(iso: &str) -> i64 {
    iso.parse::<Timestamp>().unwrap().as_millisecond()
}
fn input(id: &str, when: i64, source: &str) -> CanonicalUsageInput {
    CanonicalUsageInput {
        record_key: id.into(),
        source_kind: source.into(),
        provider_instance: "claude-code".into(),
        account_scope: "local".into(),
        model: "missing-model".into(),
        session_id: "s".into(),
        turn_id: None,
        request_id: Some(id.into()),
        dispatch_id: None,
        category: "primary".into(),
        non_cached_input: 3,
        cache_read: 1,
        cache_write_5m: 2,
        cache_write_1h: 4,
        output: 5,
        reasoning: 3,
        usage_quality: "confirmed".into(),
        reported_cost_nano: Some(0),
        observed_at_ms: when,
        correction_reason: None,
    }
}

fn new_york() -> Value {
    json!({"timezoneName":"America/New_York","calendarDays":7})
}

#[test]
fn r158_seven_local_dates_span_short_long_and_non_hour_transitions() {
    for (end, start, delta, zone) in [
        (
            "2024-03-12T03:59:59.999Z",
            "2024-03-05T05:00:00Z",
            -60,
            "America/New_York",
        ),
        (
            "2024-11-05T04:59:59.999Z",
            "2024-10-29T04:00:00Z",
            60,
            "America/New_York",
        ),
        (
            "2024-10-07T12:59:59.999Z",
            "2024-09-30T13:30:00Z",
            -30,
            "Australia/Lord_Howe",
        ),
    ] {
        let now = ms(end);
        let request = json!({"timezoneName":zone,"calendarDays":7});
        let window = Window::parse(&request, now).unwrap();
        assert_eq!(window.from, Some(ms(start)));
        assert_eq!(window.to, Some(now));
        assert_eq!(now - ms(start) + 1, (7 * 24 * 60 + delta) * 60000);
    }
}

#[test]
fn r158_filters_are_inclusive_and_bucket_each_event_by_its_own_native_offset() {
    let now = ms("2024-03-12T03:59:59.999Z");
    let mut store = OrchestrationStore::open_in_memory("calendar").unwrap();
    for (id, stamp, source) in [
        ("before", "2024-03-05T04:59:59.999Z", "claude_jsonl"),
        ("start", "2024-03-05T05:00:00Z", "claude_jsonl"),
        ("midnight-before", "2024-03-10T04:30:00Z", "claude_jsonl"),
        ("midnight-after", "2024-03-11T04:30:00Z", "claude_jsonl"),
        ("other", "2024-03-11T04:30:00Z", "codex_jsonl"),
        ("now", "2024-03-12T03:59:59.999Z", "claude_jsonl"),
        ("future", "2024-03-12T04:00:00Z", "claude_jsonl"),
    ] {
        store
            .upsert_canonical_usage(&input(id, ms(stamp), source), now)
            .unwrap();
    }
    let mut req = new_york();
    req["source"] = json!("claude_jsonl");
    let response = store.usage_summary_for(&req, now).unwrap();
    let calendar = response.calendar.unwrap();
    assert_eq!(calendar.zone, "America/New_York");
    assert_eq!(calendar.start_date.as_deref(), Some("2024-03-05"));
    assert_eq!(calendar.end_date, "2024-03-11");
    assert_eq!(calendar.source.as_deref(), Some("claude_jsonl"));
    assert_eq!(response.timezone_offset_minutes, -240);
    assert_eq!(response.total_tokens, 60);
    assert_eq!(response.total_cache_write_one_hour, 16);
    assert_eq!(response.total_reasoning, 12);
    assert_eq!(response.pricing_gap_count, 4);
    assert_eq!(response.estimated_records, 0);
    assert_eq!(response.reported_records, 4);
    assert_eq!(response.known_reported_nano_usd, "0");
    assert_eq!(response.daily_buckets.len(), 3);
    for (row, (date, total)) in response.daily_buckets.iter().zip([
        ("2024-03-05", 15),
        ("2024-03-09", 15),
        ("2024-03-11", 30),
    ]) {
        assert_eq!(row["day"], date);
        assert_eq!(row["totalTokens"], total);
    }
    let all = store
        .usage_summary_for(&json!({"timezoneName":"America/New_York"}), now)
        .unwrap();
    assert_eq!(all.total_tokens, 90);
    assert!(all.calendar.unwrap().start_date.is_none());
    assert_eq!(all.daily_buckets[0]["day"], "2024-03-04");
    let old = store
        .query_usage_summary(None, None, None, -240, now)
        .unwrap();
    assert_eq!(old.total_tokens, 105);
    assert!(old.calendar.is_none());
    assert_eq!(old.daily_buckets[0]["day"], "2024-03-05");
}

#[test]
fn r158_both_repeated_hours_belong_to_the_same_local_day() {
    let window = Window::parse(&new_york(), ms("2024-11-04T02:00:00Z")).unwrap();
    for (time, expected) in [
        ("2024-11-03T04:30:00Z", "2024-11-03"),
        ("2024-11-03T05:30:00Z", "2024-11-03"),
        ("2024-11-03T06:30:00Z", "2024-11-03"),
        ("2024-11-04T04:30:00Z", "2024-11-03"),
        ("2024-11-04T05:00:00Z", "2024-11-04"),
    ] {
        assert_eq!(window.day(ms(time)).unwrap(), expected);
    }
}

#[test]
fn r158_bad_calendar_or_ambiguous_boundary_cannot_expand_the_query() {
    for params in [
        json!({"timezoneName":"Missing/Unknown"}),
        json!({"timezoneName":"../../etc/localtime"}),
        json!({"timezoneName":"UTC","calendarDays":8}),
        json!({"calendarDays":7}),
        json!({"timezoneName":"UTC","timezoneOffsetMinutes":0}),
        json!({"timezoneName":"UTC","fromMs":1}),
        json!({"timezoneName":"UTC","toMs":2}),
        json!({"timezoneOffsetMinutes":4294967296_i64}),
        json!({"fromMs":2,"toMs":1}),
        json!({"fromMs":"1"}),
        json!({"source":[]}),
    ] {
        assert!(Window::parse(&params, 1).is_err(), "{params}");
    }
    for days in [7, 30, 92] {
        assert!(
            Window::parse(
                &json!({"calendarDays":days,"timezoneName":"UTC"}),
                ms("2024-01-01T00:00:00Z")
            )
            .is_ok()
        );
    }
}

#[test]
fn r158_malformed_rows_negative_counters_and_overflow_never_look_like_zero() {
    let mut s = OrchestrationStore::open_in_memory("calendar").unwrap();
    s.upsert_canonical_usage(&input("a", 1, "claude_jsonl"), 1)
        .unwrap();
    s.upsert_canonical_usage(&input("b", 2, "claude_jsonl"), 2)
        .unwrap();
    for statement in [
        "UPDATE usage_records SET input_tokens=-1",
        "UPDATE usage_records SET input_tokens='bad'",
        "UPDATE usage_records SET observed_at_ms=9223372036854775807",
        "UPDATE usage_records SET reported_cost_nano='broken'",
        "UPDATE usage_records SET reported_cost_nano='340282366920938463463374607431768211455'",
        "UPDATE usage_records SET input_tokens=9223372036854775807",
    ] {
        s.conn.execute_batch("SAVEPOINT invalid_row").unwrap();
        s.conn.execute(statement, []).unwrap();
        assert!(s.usage_summary_for(&json!({}), 55).is_err(), "{statement}");
        s.conn
            .execute_batch("ROLLBACK TO invalid_row; RELEASE invalid_row;")
            .unwrap();
    }
    assert_eq!(
        s.usage_summary_for(&json!({}), 55).unwrap().total_tokens,
        30
    );
}
