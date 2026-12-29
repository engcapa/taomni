use super::*;

fn update(kind: &str, state: &str) -> Value {
    json!({"sessionId":"s","update":{"sessionUpdate":kind,"state":state,
        "messageId":"m","stopReason":"end_turn","background":[]}})
}

fn resume() -> State {
    let mut state = State::default();
    state
        .begin(1, "session/resume", &json!({"sessionId":"s"}), None)
        .unwrap();
    state
}

fn prompt(state: &mut State) -> Result<(), OrchestrationError> {
    state.begin(2, "session/prompt", &json!({"sessionId":"s"}), Some("s"))
}

#[test]
fn r60_resume_requires_ordered_replay_and_matching_current_state_before_reply() {
    let idle = update("state_update", "idle");
    let replay = update("replay_complete", "");
    let mut wrong = idle.clone();
    wrong["sessionId"] = json!("other");
    for events in [
        vec![],
        vec![&idle],
        vec![&idle, &replay],
        vec![&replay, &wrong],
    ] {
        let mut s = resume();
        for event in events {
            s.observe(event, None).unwrap();
        }
        assert!(s.complete_open(1, &json!({})).is_err());
        assert!(prompt(&mut s).is_err());
    }
    let mut s = resume();
    s.observe(&replay, None).unwrap();
    s.observe(&update("state_update", "running"), None).unwrap();
    assert_eq!(
        s.complete_open(1, &json!({})).unwrap().as_deref(),
        Some("s")
    );
    assert!(prompt(&mut s).is_err());
    s.observe(&idle, Some("s")).unwrap();
    assert!(s.drain().is_empty());
    prompt(&mut s).unwrap();
    let mut fresh = State::default();
    fresh.begin(1, "session/new", &json!({}), None).unwrap();
    fresh.observe(&idle, None).unwrap();
    assert!(fresh.complete_open(1, &json!({})).is_err());
}

#[test]
fn r60_insertion_and_live_idle_are_independent_and_duplicates_do_not_complete_twice() {
    for early in [false, true] {
        let mut s = State::default();
        prompt(&mut s).unwrap();
        let ack = json!({"messageId":"m"});
        if !early {
            s.accept(&ack).unwrap();
        }
        assert!(s.drain().is_empty());
        for event in [
            update("user_message", ""),
            update("state_update", "idle"),
            update("state_update", "requires_action"),
            update("state_update", "running"),
            update("state_update", "idle"),
            update("state_update", "idle"),
        ] {
            s.observe(&event, Some("s")).unwrap();
        }
        if early {
            assert!(s.drain().is_empty());
            s.accept(&ack).unwrap();
        }
        assert!(
            matches!(s.drain().as_slice(),[AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn")
        );
        assert!(s.drain().is_empty());
        prompt(&mut s).unwrap();
        s.observe(&update("user_message", ""), Some("s")).unwrap();
        assert!(s.accept(&json!({"messageId":"other"})).is_err());
        assert!(s.accept(&json!({"stopReason":"end_turn"})).is_err());
        s.disconnect();
        assert!(s.accept(&ack).is_err());
        assert!(prompt(&mut s).is_err());
    }
}

#[test]
fn r60_v2_requires_info_and_typed_permission_subject() {
    assert!(initialize(&json!({"agentInfo":{"name":"x","version":"1"}})).is_err());
    assert!(initialize(&json!({"info":{"name":"x","version":"2"},"capabilities":{"session":{"mcp":{"stdio":{}}}}})).unwrap());
    assert_eq!(
        permission(&json!({"title":"allow","toolCall":{"toolCallId":"id"}})),
        None
    );
    assert_eq!(
        permission(&json!({"title":"allow","subject":{"type":"command","toolCallId":"id"}})),
        None
    );
    assert_eq!(
        permission(
            &json!({"title":"allow","subject":{"type":"tool_call","toolCall":{"toolCallId":"id"}}})
        ),
        Some(("allow", "id"))
    );
}

fn running() -> State {
    let mut state = State::default();
    prompt(&mut state).unwrap();
    state.accept(&json!({"messageId":"m"})).unwrap();
    state
        .observe(&update("user_message", ""), Some("s"))
        .unwrap();
    state
        .observe(&update("state_update", "running"), Some("s"))
        .unwrap();
    assert_eq!(state.drain(), vec![AdapterEvent::ForegroundRunning]);
    state
}

fn with_list(list: Value) -> Value {
    let mut idle = update("state_update", "idle");
    idle["update"]["background"] = list;
    idle
}

#[test]
fn r115_live_background_snapshots_require_explicit_clear_before_releasing() {
    let mut state = running();
    let waiting = with_list(json!([
        {"type":"terminal","terminalId":"private"},
        {"type":"tool_call","toolCallId":"private"},
        {"type":"subagent","sessionId":"child"},
        {"type":"future_type"}
    ]));
    state.observe(&waiting, Some("s")).unwrap();
    let events = state.drain();
    assert!(
        matches!(&events[..],[AdapterEvent::AcpBackground{activity:Some(a)}] if a.reported&&a.terminals==1&&a.tool_calls==1&&a.subagents==1&&a.other==1)
    );
    assert!(!serde_json::to_string(&events).unwrap().contains("private"));
    state.observe(&waiting, Some("s")).unwrap();
    assert!(state.drain().is_empty());
    assert!(prompt(&mut state).is_err());
    let mut absent = update("state_update", "idle");
    absent["update"]
        .as_object_mut()
        .unwrap()
        .remove("background");
    state.observe(&absent, Some("s")).unwrap();
    assert!(
        matches!(state.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if !a.reported)
    );
    let idle = with_list(json!([]));
    state.observe(&idle, Some("other")).unwrap();
    assert!(state.drain().is_empty());
    state.observe(&idle, Some("s")).unwrap();
    assert!(matches!(state.drain().as_slice(),[
        AdapterEvent::AcpBackground{activity:None},AdapterEvent::ForegroundEnded{stop_reason}
    ] if stop_reason=="end_turn"));
    state.observe(&idle, Some("s")).unwrap();
    assert!(state.drain().is_empty());
    prompt(&mut state).unwrap();
}

#[test]
fn r115_background_moving_to_foreground_reopens_only_the_original_turn() {
    let mut state = running();
    state
        .observe(&with_list(json!([{"type":"unknown"}])), Some("s"))
        .unwrap();
    assert_eq!(state.drain().len(), 1);
    state
        .observe(&update("state_update", "running"), Some("s"))
        .unwrap();
    assert_eq!(
        state.drain(),
        vec![
            AdapterEvent::AcpBackground { activity: None },
            AdapterEvent::ForegroundRunning
        ]
    );
    let mut stop = update("state_update", "idle");
    stop["update"]["stopReason"] = json!("cancelled");
    state.observe(&stop, Some("s")).unwrap();
    assert_eq!(
        state.drain(),
        vec![AdapterEvent::ForegroundEnded {
            stop_reason: "cancelled".into()
        }]
    );
}

#[test]
fn r115_stale_replay_duplicate_references_and_missing_capabilities_cannot_start_work() {
    for bad in [
        json!({}),
        json!([{"type":"terminal"}]),
        json!([{"type":"subagent","sessionId":"s"}]),
        json!([{"type":"tool_call","toolCallId":"x"},{"type":"tool_call","toolCallId":"x"}]),
        json!(vec![json!({"type":"new"}); 1025]),
    ] {
        assert!(running().observe(&with_list(bad), Some("s")).is_err());
    }
    for missing in [json!({}), json!({"session":null}), json!({"session":false})] {
        assert!(
            initialize(&json!({"info":{"name":"test","version":"2.0"},"capabilities":missing}))
                .is_err()
        );
    }
    for uncertain in [
        Value::Null,
        json!([{"type":"subagent","sessionId":"child"}]),
    ] {
        let mut state = resume();
        state
            .observe(&update("state_update", "idle"), None)
            .unwrap();
        state.observe(&update("replay_complete", ""), None).unwrap();
        state.observe(&with_list(uncertain), None).unwrap();
        state.complete_open(1, &json!({})).unwrap();
        assert!(prompt(&mut state).is_err());
        state
            .observe(&update("state_update", "idle"), Some("s"))
            .unwrap();
        prompt(&mut state).unwrap();
    }
}

#[test]
fn r115_parent_close_suppresses_normal_idle_and_requires_foreground_stop() {
    let mut early = running();
    early
        .begin(7, "session/close", &json!({"sessionId":"s"}), Some("s"))
        .unwrap();
    assert!(early.complete_open(7, &json!({})).is_err());
    let mut state = running();
    assert!(
        state
            .begin(7, "session/close", &json!({"sessionId":"child"}), Some("s"))
            .is_err()
    );
    state
        .begin(8, "session/close", &json!({"sessionId":"s"}), Some("s"))
        .unwrap();
    assert!(!state.can_request());
    let mut final_update = with_list(json!([{"type":"terminal","terminalId":"pending"}]));
    final_update["update"]["stopReason"] = json!("cancelled");
    state.observe(&final_update, Some("s")).unwrap();
    assert!(state.drain().is_empty());
    state.complete_open(8, &json!({})).unwrap();
    assert!(state.observe(&final_update, Some("s")).is_err());
    assert!(prompt(&mut state).is_err());
}

#[path = "acp_entity_tests.rs"]
mod controls;

#[test]
fn r421_only_the_awaiting_prompt_can_open_an_approved_snapshot() {
    for path in ["closed", "started", "accepted", "observed", "disconnected"] {
        let mut s = State::default();
        assert!(!s.awaiting_snapshot());
        s.begin(
            3,
            "session/prompt",
            &json!({"sessionId":"root"}),
            Some("root"),
        )
        .unwrap();
        assert!(s.awaiting_snapshot());
        match path {
            "closed"=>s.begin(4,"session/close",&json!({"sessionId":"root"}),Some("root")).unwrap(),
            "started"=>s.observe(&json!({"sessionId":"root","update":{"sessionUpdate":"state_update","state":"running","background":[]}}),Some("root")).unwrap(),
            "observed"=>s.observe(&json!({"sessionId":"root","update":{"sessionUpdate":"user_message","messageId":"new"}}),Some("root")).unwrap(),
            "accepted"=>{s.accept(&json!({"messageId":"one"})).unwrap();}
            _=>s.disconnect(),
        }
        assert!(!s.awaiting_snapshot(), "{path}");
    }
}
