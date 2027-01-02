//! Context-derived model evidence is local to a validated native thread.
use super::*;
use serde_json::json;

fn header(thread: &str) -> Value {
    json!({"type":"session_meta","payload":{"id":thread}})
}

fn context(thread: Option<Value>) -> Value {
    let mut row = json!({"type":"turn_context","payload":{"turn_id":"turn","model":"gpt-5-codex"}});
    if let Some(thread) = thread {
        row["payload"]["thread_id"] = thread;
    }
    row
}

fn response(thread: &str, model: Option<Value>) -> Value {
    let mut row = json!({"timestamp":"2026-12-25T00:00:00.100Z","type":"token_usage_record",
        "payload":{"thread_id":thread,"turn_id":"turn","response_id":"response",
            "usage":{"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,"reasoning_output_tokens":3}}});
    if let Some(model) = model {
        row["payload"]["model"] = model;
    }
    row
}

fn counter() -> Value {
    let counts = json!({"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,
        "reasoning_output_tokens":3});
    json!({"timestamp":"2026-12-25T00:00:00.100Z","type":"event_msg","payload":{
        "type":"token_count","info":{"total_token_usage":counts,"last_token_usage":counts}}})
}

fn read(cur: &mut CodexCumulativeCursor, row: Value) -> Option<Vec<CanonicalUsageInput>> {
    cur.line_no += 1;
    parse_codex_jsonl_entry(&row, "account", "file", 1, cur.line_no, cur, 0)
}

fn prepared() -> CodexCumulativeCursor {
    let mut cur = CodexCumulativeCursor::default();
    assert!(read(&mut cur, header("thread")).unwrap().is_empty());
    assert!(read(&mut cur, context(None)).unwrap().is_empty());
    cur
}

#[test]
fn r2951_foreign_or_malformed_context_thread_clears_every_derived_model_path() {
    for bad in [
        json!("foreign"),
        json!(null),
        json!(false),
        json!(""),
        json!("bad/path"),
        json!("x".repeat(257)),
    ] {
        let mut cur = prepared();
        assert!(read(&mut cur, context(Some(bad))).is_none());
        assert!(cur.history.anonymous().is_none());
        for model in [None, Some(Value::Null)] {
            assert!(read(&mut cur, response("thread", model)).is_none());
        }
        assert!(read(&mut cur, counter()).is_none());
        assert!(!cur.initialized);
        let explicit = read(&mut cur, response("thread", Some(json!("own-model")))).unwrap();
        assert_eq!(
            (explicit[0].session_id.as_str(), explicit[0].model.as_str()),
            ("thread", "own-model")
        );
    }

    let mut cur = prepared();
    assert_eq!(
        read(&mut cur, counter()).unwrap()[0].usage_quality,
        "snapshot"
    );
    assert!(read(&mut cur, context(Some(json!("foreign")))).is_none());
    assert!(cur.interrupted);
    assert!(read(&mut cur, context(None)).unwrap().is_empty());
    let mut resumed = counter();
    resumed["payload"]["info"]["total_token_usage"]["input_tokens"] = json!(13);
    resumed["payload"]["info"]["last_token_usage"] = json!({"input_tokens":1,"output_tokens":0});
    let baseline = read(&mut cur, resumed).unwrap().remove(0);
    assert_eq!(baseline.usage_quality, "unallocated");
    assert_eq!(baseline.non_cached_input, 0);
    assert!(baseline.turn_id.is_none() && baseline.request_id.is_none());
}

#[test]
fn r2952_context_without_valid_header_cannot_supply_a_model_but_explicit_record_still_can() {
    let mut cur = CodexCumulativeCursor::default();
    assert!(read(&mut cur, context(None)).unwrap().is_empty());
    assert!(cur.history.anonymous().is_none());
    assert!(read(&mut cur, response("foreign", None)).is_none());
    assert!(read(&mut cur, response("foreign", Some(Value::Null))).is_none());
    assert!(read(&mut cur, context(Some(json!("foreign")))).is_none());
    let explicit = read(&mut cur, response("foreign", Some(json!("own-model")))).unwrap();
    assert_eq!(explicit[0].model, "own-model");
    assert_eq!(explicit[0].session_id, "foreign");

    assert!(read(&mut cur, header("bad/path")).is_none());
    assert!(read(&mut cur, context(None)).unwrap().is_empty());
    assert!(read(&mut cur, response("foreign", Some(json!("own-model")))).is_none());
    assert!(read(&mut cur, header("thread")).unwrap().is_empty());
    assert!(read(&mut cur, response("thread", None)).is_none());
    assert!(read(&mut cur, context(None)).unwrap().is_empty());
    assert_eq!(
        read(&mut cur, response("thread", None)).unwrap()[0].model,
        "gpt-5-codex"
    );
}

#[test]
fn r2953_old_cursor_context_without_thread_witness_must_rebind_without_resetting_counters() {
    let mut cur = prepared();
    assert_eq!(
        read(&mut cur, counter()).unwrap()[0].usage_quality,
        "snapshot"
    );
    let mut state = serde_json::to_value(&cur).unwrap();
    // The old shape carried the pair but neither checked its optional
    // thread nor recorded the proof that made it usable.
    state["history"]
        .as_object_mut()
        .unwrap()
        .remove("context_thread");
    let mut old: CodexCumulativeCursor = serde_json::from_value(state.clone()).unwrap();
    assert_eq!(old.line_no, cur.line_no);
    assert_eq!(
        (
            old.last_input,
            old.last_cached,
            old.last_output,
            old.last_reasoning
        ),
        (
            cur.last_input,
            cur.last_cached,
            cur.last_output,
            cur.last_reasoning
        )
    );
    assert!(old.initialized);
    assert!(old.history.anonymous().is_none());
    assert!(read(&mut old, response("thread", None)).is_none());
    assert!(
        read(&mut old, context(Some(json!("thread"))))
            .unwrap()
            .is_empty()
    );
    let mut rebound: CodexCumulativeCursor =
        serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
    let row = read(&mut rebound, response("thread", None))
        .unwrap()
        .remove(0);
    assert_eq!(
        (row.session_id.as_str(), row.model.as_str()),
        ("thread", "gpt-5-codex")
    );
    assert_eq!(row.record_key, "codex:account:thread:response");
    assert_eq!(
        (
            row.non_cached_input,
            row.cache_read,
            row.output,
            row.reasoning
        ),
        (10, 2, 4, 3)
    );
    assert!(read(&mut rebound, counter()).unwrap().is_empty());
    assert_eq!(rebound.last_input, cur.last_input);
}

#[test]
fn r2954_child_own_context_is_bound_but_parent_copies_and_anonymous_fork_are_not() {
    let mut cur = CodexCumulativeCursor::default();
    let mut fork = header("child");
    fork["payload"]["forked_from_id"] = json!("parent");
    assert!(read(&mut cur, fork).unwrap().is_empty());
    assert!(read(&mut cur, context(Some(json!("parent")))).is_none());
    assert!(read(&mut cur, response("child", None)).is_none());
    assert!(
        read(&mut cur, response("parent", Some(json!("other-model"))))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        read(&mut cur, response("child", Some(json!("own-model")))).unwrap()[0].model,
        "own-model"
    );
    assert!(
        read(&mut cur, context(Some(json!("child"))))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        read(&mut cur, response("child", Some(Value::Null))).unwrap()[0].model,
        "gpt-5-codex"
    );
    assert!(read(&mut cur, counter()).unwrap().is_empty());
    let mut copied = context(Some(json!("child")));
    copied["copied_from_fork"] = json!(true);
    assert!(read(&mut cur, copied).unwrap().is_empty());
    assert!(read(&mut cur, response("child", None)).is_none());
    assert!(!cur.initialized);
}

fn next_context() -> Value {
    let mut row = context(Some(json!("thread")));
    row["payload"]["turn_id"] = json!("next");
    row["payload"]["model"] = json!("claude-opus-4");
    row
}

fn increment(total_input: u64) -> Value {
    let mut row = counter();
    row["payload"]["info"]["total_token_usage"]["input_tokens"] = json!(total_input);
    row["payload"]["info"]["last_token_usage"] = json!({"input_tokens":1,"output_tokens":0});
    row
}

fn assert_gap_then_resume(mut cur: CodexCumulativeCursor) {
    // A scan/page boundary must preserve the discontinuity as well as
    // the previous numeric counter. The new context alone cannot bridge it.
    cur = serde_json::from_value(serde_json::to_value(&cur).unwrap()).unwrap();
    assert_eq!(cur.last_input, 12);
    assert!(cur.initialized);
    assert!(read(&mut cur, next_context()).unwrap().is_empty());
    let gap = read(&mut cur, increment(13)).unwrap().remove(0);
    assert_eq!(gap.usage_quality, "unallocated");
    assert_eq!(
        gap.correction_reason.as_deref(),
        Some("cumulative_baseline")
    );
    assert_eq!(
        (
            gap.non_cached_input,
            gap.cache_read,
            gap.output,
            gap.reasoning
        ),
        (0, 0, 0, 0)
    );
    assert!(gap.turn_id.is_none() && gap.request_id.is_none() && gap.dispatch_id.is_none());
    let new = read(&mut cur, increment(14)).unwrap().remove(0);
    assert_eq!(
        (new.usage_quality.as_str(), new.model.as_str()),
        ("snapshot", "claude-opus-4")
    );
    assert_eq!(new.turn_id.as_deref(), Some("next"));
    assert_eq!(new.non_cached_input, 1);
    assert!(new.request_id.is_none() && new.dispatch_id.is_none());
    assert!(read(&mut cur, increment(14)).unwrap().is_empty());
}

fn copied_context_gap(outer: bool) {
    let mut cur = prepared();
    let original = read(&mut cur, counter()).unwrap().remove(0);
    assert_eq!(original.usage_quality, "snapshot");
    let mut copied = context(None);
    if outer {
        copied["copied_from_fork"] = json!(true);
    } else {
        copied["payload"]["copied_from_fork"] = json!(true);
    }
    assert!(read(&mut cur, copied).unwrap().is_empty());
    assert!(cur.history.anonymous().is_none());
    // A valid response carries independent model/turn evidence even
    // when its cumulative counter must establish a new baseline.
    let explicit = read(&mut cur, response("thread", Some(json!("own-model"))))
        .unwrap()
        .remove(0);
    assert_eq!(explicit.model, "own-model");
    assert_gap_then_resume(cur);
}

#[test]
fn r2951_outer_copied_context_never_bridges_the_previous_cumulative_counter() {
    copied_context_gap(true);
}

#[test]
fn r2951_payload_copied_context_never_bridges_the_previous_cumulative_counter() {
    copied_context_gap(false);
}

fn header_gap(broken: Value, accepted: bool) {
    let mut cur = prepared();
    assert_eq!(
        read(&mut cur, counter()).unwrap()[0].usage_quality,
        "snapshot"
    );
    let retired = read(&mut cur, broken);
    assert_eq!(retired.is_some(), accepted);
    assert!(cur.history.anonymous().is_none());
    assert!(read(&mut cur, header("thread")).unwrap().is_empty());
    assert_gap_then_resume(cur);
}

#[test]
fn r2951_malformed_header_cannot_be_repaired_by_a_later_healthy_header_alone() {
    header_gap(header("bad/thread"), false);
    header_gap(json!({"type":"session_meta","payload":null}), false);
}

#[test]
fn r2951_copied_header_cannot_be_repaired_by_a_later_healthy_header_alone() {
    let mut top_copy = header("thread");
    top_copy["copied_from_fork"] = json!(true);
    header_gap(top_copy, true);
    let mut payload_copy = header("thread");
    payload_copy["payload"]["copied_from_fork"] = json!(true);
    header_gap(payload_copy, true);
}

#[test]
fn r2951_valid_other_header_then_return_cannot_bridge_old_counter() {
    header_gap(header("other"), true);
    let mut fork = header("thread");
    fork["payload"]["forked_from_id"] = json!("parent");
    header_gap(fork, true);
}

#[test]
fn r2951_repeated_valid_same_header_and_new_bound_context_preserve_a_verified_delta() {
    let mut cur = prepared();
    assert_eq!(
        read(&mut cur, counter()).unwrap()[0].usage_quality,
        "snapshot"
    );
    assert!(read(&mut cur, header("thread")).unwrap().is_empty());
    assert!(read(&mut cur, next_context()).unwrap().is_empty());
    let row = read(&mut cur, increment(13)).unwrap().remove(0);
    assert_eq!(
        (row.usage_quality.as_str(), row.model.as_str()),
        ("snapshot", "claude-opus-4")
    );
    assert_eq!(row.turn_id.as_deref(), Some("next"));
    assert_eq!(row.non_cached_input, 1);
    assert!(read(&mut cur, increment(13)).unwrap().is_empty());
}

#[test]
fn r2951_legacy_context_without_turn_is_accepted_but_cannot_bridge_anonymous_counter() {
    for turn in [None, Some(Value::Null)] {
        let mut cur = prepared();
        assert_eq!(
            read(&mut cur, counter()).unwrap()[0].usage_quality,
            "snapshot"
        );
        let mut legacy = context(None);
        match turn {
            None => {
                legacy["payload"].as_object_mut().unwrap().remove("turn_id");
            }
            Some(value) => legacy["payload"]["turn_id"] = value,
        }
        // Old logs omit the turn. Continue accepting the row, without
        // letting the first later valid turn inherit an unowned delta.
        assert!(read(&mut cur, legacy).unwrap().is_empty());
        assert!(cur.history.anonymous().is_none());
        assert_eq!(
            read(&mut cur, response("thread", Some(json!("own-model")))).unwrap()[0].model,
            "own-model"
        );
        assert_gap_then_resume(cur);
    }
}
