use super::*;

fn observe(state: &mut State, session: &str, update: Value) {
    state
        .observe(&json!({"sessionId":session,"update":update}), Some("s"))
        .unwrap();
}

fn terminal(id: &str) -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":id,"capabilities":{"cancel":{}}})
}

fn tool(id: &str) -> Value {
    json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":"in_progress","capabilities":{"cancel":{}}})
}

fn wait(state: &mut State, list: Value) {
    state.observe(&with_list(list), Some("s")).unwrap();
    state.drain();
}

fn inspect(state: &mut State) -> Value {
    state.inspect("current".into(), 100).unwrap()
}
fn select(state: &mut State, review: &Value, index: usize) -> Selection {
    let row = &review["items"][index];
    state
        .select(
            review["review"].as_str().unwrap(),
            row["ordinal"].as_u64().unwrap() as usize,
            "current",
            101,
        )
        .unwrap()
}

#[test]
fn r122_acp_uses_live_capability_and_exact_rpc_without_releasing_slot() {
    let mut state = running();
    observe(&mut state, "s", terminal("private"));
    observe(&mut state, "s", tool("private"));
    assert!(state.inspect("current".into(), 100).is_err());
    wait(
        &mut state,
        json!([
            {"type":"terminal","terminalId":"private"},{"type":"tool_call","toolCallId":"private"},
            {"type":"terminal","terminalId":"unannounced"},{"type":"future"}
        ]),
    );
    let old = inspect(&mut state);
    let view = inspect(&mut state);
    assert_eq!(
        view["items"],
        json!([
            {"kind":"terminal","ordinal":1,"parent":0,"attempted":false},
            {"kind":"toolCall","ordinal":2,"parent":0,"attempted":false},
        ])
    );
    assert!(!view.to_string().contains("private"));
    assert!(
        state
            .select(old["review"].as_str().unwrap(), 1, "current", 101)
            .is_err()
    );
    let token = view["review"].as_str().unwrap();
    assert!(state.select(token, 1, "other", 101).is_err());
    assert!(state.select(token, 1, "current", 60100).is_err());
    assert!(state.select(token, 3, "current", 101).is_err());
    let term = select(&mut state, &view, 0);
    assert_eq!(term.method, "terminal/cancel");
    assert_eq!(term.params, json!({"sessionId":"s","terminalId":"private"}));
    assert!(state.current(&term, 102));
    assert!(!state.current(&term, 60100));
    assert!(state.select(token, 1, "current", 102).is_err());
    let next = inspect(&mut state);
    assert_eq!(next["items"][0]["attempted"], true);
    assert!(
        state
            .select(next["review"].as_str().unwrap(), 1, "current", 102)
            .is_err()
    );
    let call = select(&mut state, &next, 1);
    assert_eq!(call.method, "tool_call/cancel");
    assert_eq!(call.params, json!({"sessionId":"s","toolCallId":"private"}));
    assert!(state.current(&call, 103));
    observe(
        &mut state,
        "s",
        json!({"sessionUpdate":"tool_call_update","toolCallId":"private","status":"cancelled"}),
    );
    assert!(!state.current(&call, 104));
    observe(
        &mut state,
        "s",
        json!({"sessionUpdate":"terminal_update","terminalId":"private","exitStatus":{"exitCode":0}}),
    );
    assert!(state.drain().is_empty());
    assert_eq!(inspect(&mut state)["items"], json!([]));
    assert!(prompt(&mut state).is_err());
    state.observe(&with_list(json!([])), Some("s")).unwrap();
    assert!(matches!(
        state.drain().last(),
        Some(AdapterEvent::ForegroundEnded { .. })
    ));
}

#[test]
fn r122_queued_cancel_fails_after_capability_revocation_lockstep_or_close() {
    for mutation in [
        "nil",
        "empty",
        "unknown",
        "false",
        "cancelNull",
        "exited",
        "removed",
        "waiting",
        "close",
        "failed",
    ] {
        let mut s = running();
        observe(&mut s, "s", terminal("t"));
        wait(&mut s, json!([{"type":"terminal","terminalId":"t"}]));
        let view = inspect(&mut s);
        observe(
            &mut s,
            "s",
            json!({"sessionUpdate":"terminal_update","terminalId":"t","output":"not included"}),
        );
        let choice = select(&mut s, &view, 0);
        assert!(s.current(&choice, 102));
        match mutation {
            "removed" => wait(&mut s, json!([])),
            "waiting" => wait(&mut s, Value::Null),
            "close" => s
                .begin(5, "session/close", &json!({"sessionId":"s"}), Some("s"))
                .unwrap(),
            "failed" => s.disconnect(),
            other => {
                let mut patch = terminal("t");
                if other == "exited" {
                    patch["exitStatus"] = json!({});
                } else {
                    patch["capabilities"] = match other {
                        "nil" => Value::Null,
                        "empty" => json!({}),
                        "unknown" => json!({"send":{}}),
                        "false" => json!({"cancel":true}),
                        "cancelNull" => json!({"cancel":null}),
                        _ => unreachable!(),
                    };
                }
                observe(&mut s, "s", patch);
            }
        }
        assert!(!s.current(&choice, 102), "{mutation}");
        if let Ok(view) = s.inspect("current".into(), 103) {
            assert_eq!(view["items"], json!([]), "{mutation}");
        }
    }
}

#[test]
fn r122_nested_cancellation_uses_child_owner_and_never_grants_sibling_authority() {
    let mut s = running();
    observe(
        &mut s,
        "s",
        json!({"sessionUpdate":"subagent_update","sessionId":"secret-child",
        "state":{"state":"running","background":[]},"capabilities":{"cancel":{}}}),
    );
    observe(&mut s, "secret-child", terminal("inner"));
    observe(
        &mut s,
        "secret-child",
        json!({"sessionUpdate":"state_update","state":"running",
        "background":[{"type":"terminal","terminalId":"inner"}]}),
    );
    observe(&mut s, "not-a-child", terminal("private"));
    wait(
        &mut s,
        json!([{"type":"subagent","sessionId":"secret-child"}]),
    );
    let view = inspect(&mut s);
    assert_eq!(view["items"].as_array().unwrap().len(), 2);
    assert!(!view.to_string().contains("secret-child"));
    assert_eq!(view["items"][1]["parent"], 1);
    let child = select(&mut s, &view, 0);
    assert_eq!(child.method, "session/cancel");
    assert_eq!(child.params, json!({"sessionId":"secret-child"}));
    observe(
        &mut s,
        "secret-child",
        json!({"sessionUpdate":"state_update","state":"idle","stopReason":"cancelled",
        "background":[{"type":"terminal","terminalId":"inner"}]}),
    );
    let view = inspect(&mut s);
    assert_eq!(view["items"].as_array().unwrap().len(), 1);
    let inner = select(&mut s, &view, 0);
    assert_eq!(
        inner.params,
        json!({"sessionId":"secret-child","terminalId":"inner"})
    );
    observe(
        &mut s,
        "s",
        json!({"sessionUpdate":"subagent_update","sessionId":"secret-child","state":{"state":"running"}}),
    );
    assert!(!s.current(&child, 103));
    let next = inspect(&mut s);
    assert_eq!(next["items"][0]["attempted"], false);
    assert!(s.observe(&json!({"sessionId":"secret-child","update":{"sessionUpdate":"subagent_update","sessionId":"s"}}),Some("s")).is_err());
}

#[test]
fn r122_each_child_resume_needs_its_own_replay_marker_and_fresh_capabilities() {
    let mut s = resume();
    let announce =
        json!({"sessionUpdate":"subagent_update","sessionId":"child","capabilities":{"cancel":{}}});
    observe(&mut s, "s", announce);
    observe(&mut s, "child", tool("restored"));
    s.observe(&update("replay_complete", ""), None).unwrap();
    s.observe(&with_list(json!([])), None).unwrap();
    s.complete_open(1, &json!({})).unwrap();
    prompt(&mut s).unwrap();
    s.accept(&json!({"messageId":"m"})).unwrap();
    s.observe(&update("user_message", ""), Some("s")).unwrap();
    s.observe(&update("state_update", "running"), Some("s"))
        .unwrap();
    observe(&mut s, "child", tool("restored"));
    let live = json!({"sessionUpdate":"subagent_update","sessionId":"child","state":{"state":"running",
        "background":[{"type":"tool_call","toolCallId":"restored"}]}});
    observe(&mut s, "s", live.clone());
    wait(&mut s, json!([{"type":"subagent","sessionId":"child"}]));
    assert_eq!(inspect(&mut s)["items"], json!([]));
    observe(&mut s, "child", json!({"sessionUpdate":"replay_complete"}));
    observe(
        &mut s,
        "child",
        json!({"sessionUpdate":"tool_call_update","toolCallId":"restored","status":"in_progress"}),
    );
    assert_eq!(inspect(&mut s)["items"], json!([]));
    observe(&mut s, "child", tool("restored"));
    let view = inspect(&mut s);
    assert_eq!(view["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        select(&mut s, &view, 0).params,
        json!({"sessionId":"child","toolCallId":"restored"})
    );
    observe(
        &mut s,
        "s",
        json!({"sessionUpdate":"subagent_update","sessionId":"child","capabilities":{"cancel":{}}}),
    );
    let view = inspect(&mut s);
    assert_eq!(view["items"][0]["kind"], "subagent");
    observe(&mut s, "s", live);
    assert!(
        s.select(view["review"].as_str().unwrap(), 1, "current", 101)
            .is_err()
    );
}

#[test]
fn r122_terminal_exit_final_status_and_invalid_parent_never_restore_old_authority() {
    let mut s = running();
    for phase in ["completed", "failed", "cancelled"] {
        let mut patch = tool(phase);
        patch["status"] = json!(phase);
        observe(&mut s, "s", patch);
        observe(&mut s, "s", tool(phase));
    }
    wait(
        &mut s,
        json!([{"type":"tool_call","toolCallId":"completed"},
        {"type":"tool_call","toolCallId":"failed"},{"type":"tool_call","toolCallId":"cancelled"}]),
    );
    assert_eq!(inspect(&mut s)["items"], json!([]));
    for child in ["a", "b"] {
        observe(
            &mut s,
            "s",
            json!({"sessionUpdate":"subagent_update","sessionId":child}),
        );
    }
    assert!(
        s.observe(
            &json!({"sessionId":"a","update":{"sessionUpdate":"subagent_update","sessionId":"b"}}),
            Some("s")
        )
        .is_err()
    );
}

#[test]
fn r122_foreign_frame_cannot_bind_an_unopened_tree_or_consume_a_review() {
    let mut s = State::default();
    s.observe(
        &json!({"sessionId":"outside","update":terminal("foreign")}),
        Some("different"),
    )
    .unwrap();
    prompt(&mut s).unwrap();
    s.accept(&json!({"messageId":"m"})).unwrap();
    s.observe(&update("user_message", ""), Some("s")).unwrap();
    s.observe(&update("state_update", "running"), Some("s"))
        .unwrap();
    observe(&mut s, "s", terminal("inside"));
    wait(&mut s, json!([{"type":"terminal","terminalId":"inside"}]));
    let view = inspect(&mut s);
    s.observe(&with_list(json!([])), Some("outside")).unwrap();
    assert_eq!(
        select(&mut s, &view, 0).params,
        json!({"sessionId":"s","terminalId":"inside"})
    );
}
