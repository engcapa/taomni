//! Only in-memory Codex frames, request slots and event queues.
use super::*;

type Shared = Arc<StdMutex<SharedCodex>>;
type Events = broadcast::Sender<AdapterEventEnvelope>;
type Received = broadcast::Receiver<AdapterEventEnvelope>;

fn fixture() -> (Shared, Events, Received) {
    let state = SharedCodex {
        connection: resident::Connection::new(),
        thread_id: Some("thread".into()),
        active_turn_id: Some("current".into()),
        pending_rpc: HashMap::new(),
        pending_permissions: HashMap::new(),
        liveness: LivenessState::Live,
        exit_code: None,
        source_seq: 0,
    };
    let (tx, rx) = broadcast::channel(12);
    (Arc::new(StdMutex::new(state)), tx, rx)
}

fn request(st: &Shared, params: Value) -> Option<PermissionKey> {
    resident::register(
        &mut st.lock().unwrap(),
        3,
        &json!(41),
        "item/fileChange/requestApproval",
        params,
    )
}

fn hold(st: &Shared) {
    request(
        st,
        json!({"threadId":"thread","turnId":"current","itemId":"item"}),
    )
    .unwrap();
}

fn notify(st: &Shared, tx: &Events, method: &str, params: Value) {
    handle_codex_notification(method, &params, st, tx, 9, 3);
}

fn unchanged(st: &Shared, rx: &mut Received) {
    assert!(rx.try_recv().is_err());
    let guard = st.lock().unwrap();
    assert_eq!(guard.active_turn_id.as_deref(), Some("current"));
    assert_eq!(guard.thread_id.as_deref(), Some("thread"));
    assert_eq!(guard.source_seq, 0);
    assert_eq!(guard.pending_permissions.len(), 1);
}

#[test]
fn r2701_conflicting_completion_never_retires_the_current_turn_or_approval() {
    for addition in [
        json!({"turnId":"retired"}),
        json!({"turn_id":"retired"}),
        json!({"turnId":null}),
        json!({"thread_id":"other"}),
        json!({"thread":{"id":"other"}}),
        json!({"status":"failed"}),
        json!({"status":true}),
    ] {
        let (st, tx, mut rx) = fixture();
        hold(&st);
        let mut params = json!({"threadId":"thread","turn":{"id":"current","status":"completed"}});
        params
            .as_object_mut()
            .unwrap()
            .extend(addition.as_object().unwrap().clone());
        notify(&st, &tx, "turn/completed", params);
        unchanged(&st, &mut rx);
    }
}

#[test]
fn r2701_mixed_usage_ids_cannot_account_for_two_different_turns() {
    let (st, tx, mut rx) = fixture();
    hold(&st);
    for field in ["turnId", "turn_id", "thread_id"] {
        let mut body = json!({"threadId":"thread","turn":{"id":"current"},
            "usage":{"inputTokens":4,"outputTokens":2}});
        body[field] = json!("old");
        notify(&st, &tx, "thread/tokenUsage/updated", body);
        unchanged(&st, &mut rx);
    }
}

#[test]
fn r2701_conflicting_resolution_preserves_the_original_numeric_request_without_a_turn_hint() {
    let (st, tx, mut rx) = fixture();
    hold(&st);
    for body in [
        json!({"threadId":"thread","requestId":41,"turn":{"id":"old"}}),
        json!({"threadId":"thread","requestId":41,"turn_id":"old"}),
        json!({"threadId":"thread","requestId":41,"thread_id":"other"}),
        json!({"threadId":"thread","requestId":"41"}),
    ] {
        notify(&st, &tx, "serverRequest/resolved", body);
        unchanged(&st, &mut rx);
    }
    notify(
        &st,
        &tx,
        "serverRequest/resolved",
        json!({"threadId":"thread","requestId":41}),
    );
    assert_eq!(
        rx.try_recv().unwrap().event,
        AdapterEvent::CodexRequestCleared {
            request_id: "41".into(),
            item_id: "item".into(),
        }
    );
    assert!(st.lock().unwrap().pending_permissions.is_empty());
}

#[test]
fn r2701_inconsistent_approval_does_not_consume_the_original_request_id() {
    let (st, _, _) = fixture();
    for addition in [
        json!({"turn":{"id":"old"}}),
        json!({"thread_id":"old"}),
        json!({"turn_id":42}),
    ] {
        let mut body = json!({"threadId":"thread","turnId":"current","itemId":"item"});
        body.as_object_mut()
            .unwrap()
            .extend(addition.as_object().unwrap().clone());
        assert!(request(&st, body).is_none());
    }
    hold(&st);
}

#[test]
fn r2701_consistent_nested_and_flat_turns_keep_native_id_status_and_sequence() {
    for mut body in [
        json!({"threadId":"thread","turn":{"id":"current","status":"completed"}}),
        json!({"threadId":"thread","turnId":"current","status":"completed"}),
        json!({"threadId":"thread","thread_id":"thread","thread":{"id":"thread"},
            "turnId":"current","turn_id":"current","turn":{"id":"current","status":"completed"},"status":"completed"}),
    ] {
        let (st, tx, mut rx) = fixture();
        body["tokenUsage"] =
            json!({"last":{"inputTokens":7,"cachedInputTokens":2,"outputTokens":1}});
        notify(&st, &tx, "thread/tokenUsage/updated", body.clone());
        let first = rx.try_recv().unwrap();
        assert_eq!(first.source_seq, 1);
        assert_eq!(first.session_ref, "thread");
        assert_eq!(first.turn_ref.as_deref(), Some("current"));
        assert!(matches!(first.event, AdapterEvent::UsageObserved{
            native_turn_id:Some(ref id),input:5,cache_read:2,output:1,..
        } if id == "current"));
        notify(&st, &tx, "turn/completed", body.clone());
        let ended = rx.try_recv().unwrap();
        assert_eq!(ended.source_seq, 2);
        assert_eq!(ended.turn_ref.as_deref(), Some("current"));
        assert_eq!(
            ended.event,
            AdapterEvent::ForegroundEnded {
                stop_reason: "completed".into()
            }
        );
        notify(&st, &tx, "turn/completed", body);
        assert!(rx.try_recv().is_err());
        assert!(st.lock().unwrap().active_turn_id.is_none());
    }
}

fn begin(
    st: &Shared,
    id: u64,
    method: &str,
    params: Value,
) -> oneshot::Receiver<Result<Value, String>> {
    let (reply, receiver) = oneshot::channel();
    assert!(identity::reserve(
        &mut st.lock().unwrap(),
        id,
        method,
        &params,
        reply
    ));
    receiver
}

fn complete(st: &Shared, tx: &Events, id: u64, body: Value) {
    identity::complete(&mut st.lock().unwrap(), id, Some(body), None, tx, 9, 3);
}

#[test]
fn r2702_resume_never_publishes_a_substitute_thread_or_opens_a_fallback() {
    let (st, tx, mut rx) = fixture();
    {
        let mut guard = st.lock().unwrap();
        guard.active_turn_id = None;
        guard.thread_id = None;
    }
    for body in [
        json!({"thread":{"id":"other"}}),
        json!({"thread":{"id":"saved"},"threadId":"other"}),
        json!({"thread":{"id":"saved"},"thread_id":false}),
        json!({"thread":{"id":""}}),
        json!({"thread":{"id":" saved"}}),
        json!({"threadId":"saved"}),
    ] {
        let mut receiver = begin(&st, 2, "thread/resume", json!({"threadId":"saved"}));
        complete(&st, &tx, 2, body);
        assert_eq!(receiver.try_recv().unwrap(), Ok(Value::Null));
        assert!(st.lock().unwrap().thread_id.is_none());
    }
    let mut receiver = begin(&st, 3, "thread/resume", json!({"threadId":"saved"}));
    let body = json!({"thread":{"id":"saved"},"threadId":"saved"});
    complete(&st, &tx, 3, body.clone());
    assert_eq!(receiver.try_recv().unwrap(), Ok(body));
    assert_eq!(st.lock().unwrap().thread_id.as_deref(), Some("saved"));
    complete(&st, &tx, 2, json!({"thread":{"id":"late"}}));
    assert_eq!(st.lock().unwrap().thread_id.as_deref(), Some("saved"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn r2702_inconsistent_turn_reply_never_emits_acceptance_even_with_a_matching_rpc_number() {
    let (st, tx, mut rx) = fixture();
    st.lock().unwrap().active_turn_id = None;
    for body in [
        json!({"turn":{"id":"a"},"turnId":"b"}),
        json!({"turn":{"id":"a"},"turn_id":"b"}),
        json!({"turn":{"id":"a"},"threadId":"other"}),
        json!({"turnId":"a","thread":{"id":"other"}}),
        json!({"turnId":"a","thread_id":null}),
        json!({"turnId":" "}),
        json!({"turn":{"id":"a\nb"}}),
    ] {
        let mut receiver = begin(&st, 5, "turn/start", json!({"threadId":"thread"}));
        complete(&st, &tx, 5, body);
        assert_eq!(receiver.try_recv().unwrap(), Ok(Value::Null));
        assert!(st.lock().unwrap().active_turn_id.is_none());
        assert!(rx.try_recv().is_err());
    }
    let mut receiver = begin(&st, 6, "turn/start", json!({"threadId":"thread"}));
    st.lock().unwrap().thread_id = Some("substitute".into());
    complete(&st, &tx, 6, json!({"turnId":"a"}));
    assert_eq!(receiver.try_recv().unwrap(), Ok(Value::Null));
    assert!(st.lock().unwrap().active_turn_id.is_none());
    assert!(rx.try_recv().is_err());
}

#[test]
fn r2703_quick_completion_before_the_caller_wakes_cannot_resurrect_the_finished_turn() {
    let (st, tx, mut rx) = fixture();
    {
        let mut guard = st.lock().unwrap();
        guard.thread_id = None;
        guard.active_turn_id = None;
    }
    let mut opened = begin(&st, 1, "thread/start", json!({}));
    complete(&st, &tx, 1, json!({"thread":{"id":"thread"}}));
    assert_eq!(
        identity::opened_thread(&opened.try_recv().unwrap().unwrap()),
        Some("thread")
    );
    for (index, result) in [
        json!({"turnId":"one"}),
        json!({"turn":{"id":"two"},"turn_id":"two"}),
    ]
    .into_iter()
    .enumerate()
    {
        let id = 2 + index as u64;
        let mut receiver = begin(&st, id, "turn/start", json!({"threadId":"thread"}));
        complete(&st, &tx, id, result.clone());
        let current = identity::turn(&result).unwrap();
        let signal = rx.try_recv().unwrap();
        assert_eq!(signal.session_ref, "thread");
        assert_eq!(signal.turn_ref.as_deref(), Some(current));
        assert_eq!(signal.source_seq, 1 + index as u64 * 2);
        assert_eq!(
            signal.event,
            AdapterEvent::PromptAccepted {
                turn_id: current.to_owned()
            }
        );
        if index == 1 {
            notify(
                &st,
                &tx,
                "turn/completed",
                json!({"threadId":"thread","turnId":"one","status":"completed"}),
            );
            assert!(rx.try_recv().is_err());
        }
        notify(
            &st,
            &tx,
            "turn/completed",
            json!({"threadId":"thread","turnId":current,"status":"interrupted"}),
        );
        let ended = rx.try_recv().unwrap();
        assert_eq!(ended.turn_ref.as_deref(), Some(current));
        assert_eq!(ended.source_seq, signal.source_seq + 1);
        assert_eq!(
            ended.event,
            AdapterEvent::ForegroundEnded {
                stop_reason: "interrupted".into()
            }
        );
        assert_eq!(receiver.try_recv().unwrap(), Ok(result));
        assert!(st.lock().unwrap().active_turn_id.is_none());
    }
}

#[test]
fn r2703_closed_caller_or_conflicting_reservation_cannot_adopt_a_late_reply() {
    let (st, tx, mut rx) = fixture();
    st.lock().unwrap().active_turn_id = None;
    let params = json!({"threadId":"thread"});
    let waiter = begin(&st, 6, "turn/start", params.clone());
    let (reply, _) = oneshot::channel();
    assert!(!identity::reserve(
        &mut st.lock().unwrap(),
        7,
        "turn/start",
        &params,
        reply
    ));
    drop(waiter);
    complete(&st, &tx, 6, json!({"turnId":"late"}));
    assert!(st.lock().unwrap().active_turn_id.is_none());
    let mut other = begin(&st, 8, "turn/start", params.clone());
    drop(identity::Waiter(&st, 8));
    assert!(other.try_recv().is_err());
    complete(&st, &tx, 8, json!({"turnId":"late"}));
    assert!(st.lock().unwrap().active_turn_id.is_none());
    assert!(rx.try_recv().is_err());
    let mut active = begin(&st, 9, "turn/start", params);
    complete(&st, &tx, 9, json!({"turnId":"fresh"}));
    assert_eq!(active.try_recv().unwrap(), Ok(json!({"turnId":"fresh"})));
    assert_eq!(rx.try_recv().unwrap().turn_ref.as_deref(), Some("fresh"));
}

#[test]
fn r2703_rpc_error_cannot_adopt_the_competing_result_or_poison_the_next_initialization() {
    let (st, tx, mut rx) = fixture();
    st.lock().unwrap().active_turn_id = None;
    let mut receiver = begin(&st, 9, "turn/start", json!({"threadId":"thread"}));
    identity::complete(
        &mut st.lock().unwrap(),
        9,
        Some(json!({"turnId":"forged"})),
        Some(json!({"code":41})),
        &tx,
        9,
        3,
    );
    assert!(receiver.try_recv().unwrap().is_err());
    assert!(st.lock().unwrap().active_turn_id.is_none());
    assert!(rx.try_recv().is_err());
    let mut init = begin(&st, 10, "initialize", json!({}));
    let info = json!({"userAgent":"Codex"});
    complete(&st, &tx, 10, info.clone());
    assert_eq!(init.try_recv().unwrap(), Ok(info));
    assert!(rx.try_recv().is_err());
}

#[test]
fn r2704_stop_retires_an_unanswered_start_before_a_late_acceptance() {
    let (st, tx, mut rx) = fixture();
    st.lock().unwrap().active_turn_id = None;
    let mut waiting = begin(&st, 7, "turn/start", json!({"threadId":"thread"}));
    assert!(!identity::withdraw(
        &mut st.lock().unwrap(),
        "codex stopped"
    ));
    assert_eq!(waiting.try_recv().unwrap(), Err("codex stopped".into()));
    complete(&st, &tx, 7, json!({"turn":{"id":"late"}}));
    assert!(rx.try_recv().is_err());
    assert!(st.lock().unwrap().active_turn_id.is_none());
    assert!(st.lock().unwrap().pending_rpc.is_empty());
}

#[test]
fn r2704_close_with_an_active_turn_preserves_the_unfinished_disconnect_signal() {
    let (st, tx, mut rx) = fixture();
    hold(&st);
    assert!(identity::withdraw(
        &mut st.lock().unwrap(),
        "codex stdout closed"
    ));
    notify(
        &st,
        &tx,
        "turn/completed",
        json!({"threadId":"thread","turnId":"current","status":"completed"}),
    );
    notify(
        &st,
        &tx,
        "serverRequest/resolved",
        json!({"threadId":"thread","requestId":41}),
    );
    assert!(rx.try_recv().is_err());
    assert!(st.lock().unwrap().pending_permissions.is_empty());
    assert!(!identity::withdraw(
        &mut st.lock().unwrap(),
        "codex stopped"
    ));
}

fn usage_frame(fields: Value) -> Value {
    let mut body = json!({"threadId":"thread", "turnId":"current",
        "tokenUsage":{"last":{"inputTokens":12,"cachedInputTokens":2,"outputTokens":4,
        "reasoningOutputTokens":3},"total":{"inputTokens":120,"outputTokens":40}}});
    body.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    body
}

#[test]
fn r2756_usage_rejects_conflicting_response_or_request_aliases_before_sequence() {
    for fields in [
        json!({"responseId":"r", "response_id":"other"}),
        json!({"responseId":"r", "response_id":23}),
        json!({"responseId":" r", "response_id":"r"}),
        json!({"requestId":"a", "request_id":"b"}),
        json!({"requestId":"a", "request_id":null}),
        json!({"responseId":"r", "requestId":"a", "request_id":"b"}),
        json!({"responseId":"", "requestId":"a"}),
        json!({"responseId":" r "}),
        json!({"request_id":"r\nq"}),
    ] {
        let (st, tx, mut rx) = fixture();
        hold(&st);
        notify(&st, &tx, "thread/tokenUsage/updated", usage_frame(fields));
        unchanged(&st, &mut rx);
    }
}

#[test]
fn r2757_usage_rejects_competing_channel_values_even_with_equal_totals() {
    for other in [
        json!({"input_tokens":12,"cached_input_tokens":3,"output_tokens":4,"reasoning_output_tokens":3}),
        json!({"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,"reasoning_output_tokens":1}),
        json!({"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,"reasoning_output_tokens":3,"total_tokens":17}),
        json!({"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,"reasoning_output_tokens":3,"inputTokens":4}),
    ] {
        let (st, tx, mut rx) = fixture();
        hold(&st);
        notify(
            &st,
            &tx,
            "thread/tokenUsage/updated",
            usage_frame(json!({"responseId":"r","usage":other})),
        );
        unchanged(&st, &mut rx);
    }
}

#[test]
fn r2757_matching_usage_aliases_keep_response_precedence_and_ignore_cumulative_counts() {
    for (fields, expected) in [
        (
            json!({"responseId":"r","response_id":"r","requestId":"a","request_id":"a"}),
            Some("r"),
        ),
        (json!({"response_id":"r","requestId":37}), Some("r")),
        (json!({"requestId":"a","request_id":"a"}), Some("a")),
        (json!({"responseId":null,"request_id":"a"}), Some("a")),
        (json!({"request_id":null}), None),
        (json!({}), None),
    ] {
        let (st, tx, mut rx) = fixture();
        hold(&st);
        notify(
            &st,
            &tx,
            "thread/tokenUsage/updated",
            json!({"threadId":"thread","turnId":"current","tokenUsage":{"total":{"inputTokens":120,"outputTokens":40}}}),
        );
        unchanged(&st, &mut rx);
        let mut frame = usage_frame(fields);
        frame["usage"] = json!({"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,
            "reasoning_output_tokens":3,"total_tokens":16});
        for seq in 1..=2 {
            if seq == 2 {
                frame.as_object_mut().unwrap().remove("tokenUsage");
            }
            notify(&st, &tx, "thread/tokenUsage/updated", frame.clone());
            let event = rx.try_recv().unwrap();
            assert_eq!(event.source_seq, seq);
            assert!(matches!(event.event,AdapterEvent::UsageObserved {
                input:10, cache_read:2, cache_write:0, output:4, reasoning:3,
                provider_request_id, native_turn_id, ..
            } if provider_request_id.as_deref()==expected && native_turn_id.as_deref()==Some("current")));
        }
    }
}
