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
