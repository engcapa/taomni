//! Exercise the real v2 state machine without starting a provider.
use super::super::*;
type Frames = Vec<(&'static str, Value)>;
const ROOT: &str = "private-root";
const MSG: &str = "root-accepted";
const A: &str = "private-parent";
const B: &str = "private-child";
const A_MSG: &str = "parent-message";
const B_MSG: &str = "child-message";
const OUTER_TERM: &str = "private-terminal";
const OUTER_TOOL: &str = "private-tool";
const INNER_TERM: &str = "private-inner-terminal";
const INNER_TOOL: &str = "private-inner-tool";

fn terminal(id: &str) -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":id,"capabilities":{"cancel":{}}})
}
fn tool(id: &str) -> Value {
    json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":"in_progress","capabilities":{"cancel":{}}})
}
fn child(id: &str, report: Value) -> Value {
    json!({"sessionUpdate":"subagent_update","sessionId":id,"state":report,"capabilities":{"cancel":{}}})
}
fn done(id: &str) -> Value {
    json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":"completed"})
}
fn exit(id: &str) -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":id,"exitStatus":{"exitCode":0}})
}
fn marker() -> Value {
    json!({"sessionUpdate":"replay_complete"})
}
fn user(id: &str) -> Value {
    json!({"sessionUpdate":"user_message","messageId":id})
}
fn running(list: Value) -> Value {
    json!({"sessionUpdate":"state_update","state":"running","background":list})
}
fn idle(list: Value) -> Value {
    json!({"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":list})
}
fn terminal_ref(id: &str) -> Value {
    json!({"type":"terminal","terminalId":id})
}
fn tool_ref(id: &str) -> Value {
    json!({"type":"tool_call","toolCallId":id})
}
fn child_ref(id: &str) -> Value {
    json!({"type":"subagent","sessionId":id})
}
fn outer() -> Value {
    json!([terminal_ref(OUTER_TERM), tool_ref(OUTER_TOOL), child_ref(A)])
}
fn branch() -> Value {
    json!([child_ref(B)])
}
fn inner() -> Value {
    json!([terminal_ref(INNER_TERM), tool_ref(INNER_TOOL)])
}

fn send(state: &mut State, owner: &str, update: Value) -> Result<(), OrchestrationError> {
    let bound = state.opening.is_none().then_some(ROOT);
    state.observe(&json!({"sessionId":owner,"update":update}), bound)
}

fn start(tree: bool) -> State {
    let mut state = State::default();
    if tree {
        state.enable_background_tree();
    } else {
        state.enable_background_resume();
    }
    state
        .begin(3, "session/prompt", &json!({"sessionId":ROOT}), Some(ROOT))
        .unwrap();
    state.accept(&json!({"messageId":MSG})).unwrap();
    send(&mut state, ROOT, user(MSG)).unwrap();
    send(&mut state, ROOT, running(json!([]))).unwrap();
    assert!(matches!(
        state.drain().as_slice(),
        [AdapterEvent::ForegroundRunning]
    ));
    state
}

fn frames(resume: bool) -> Frames {
    let mut data = Vec::new();
    let root_announcements = [
        (ROOT, terminal(OUTER_TERM)),
        (ROOT, tool(OUTER_TOOL)),
        (ROOT, child(A, running(branch()))),
    ];
    let nested = (A, child(B, running(inner())));
    let leaves = [(B, terminal(INNER_TERM)), (B, tool(INNER_TOOL))];
    if resume {
        data.push((ROOT, user(MSG)));
        data.extend(root_announcements.clone());
        data.push((ROOT, marker()));
    }
    data.extend(root_announcements);
    data.push((A, user(A_MSG)));
    if resume {
        data.extend([nested.clone(), (A, marker())]);
    }
    data.push(nested);
    data.push((A, running(branch())));
    data.push((B, user(B_MSG)));
    if resume {
        data.extend(leaves.clone());
        data.push((B, marker()));
    }
    data.extend(leaves);
    data.extend([(B, running(inner())), (ROOT, idle(outer()))]);
    data
}

fn original() -> State {
    let mut old = start(true);
    for (owner, frame) in frames(false) {
        send(&mut old, owner, frame).unwrap();
    }
    assert!(matches!(old.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:Some(a)}] if a.terminals==1 && a.tool_calls==1 && a.subagents==1));
    old
}

fn disconnect(state: &mut State) -> Retained {
    state.retain_running();
    state.disconnect();
    assert!(state.lost_at().is_some());
    assert_eq!(state.lost_message().as_deref(), Some(MSG));
    let proof = state.lost_background().unwrap();
    assert!(proof.prior_activity().is_empty());
    proof
}

fn waiting(proof: &Retained) -> State {
    let mut next = State::default();
    next.enable_background_tree();
    next.expect_ordered(MSG, &[]).unwrap();
    next.expect_background(proof.clone()).unwrap();
    next.begin(
        7,
        "session/resume",
        &json!({"sessionId":ROOT,"replayFrom":{"type":"start"},"mcpServers":[]}),
        None,
    )
    .unwrap();
    next
}

fn replay(next: &mut State, data: Frames) -> Result<(), OrchestrationError> {
    for (owner, frame) in data {
        send(next, owner, frame)?;
        assert!(next.drain().is_empty());
        assert!(!next.can_request());
        assert!(next.inspect("owner".into(), 7).is_err());
    }
    next.complete_open(7, &json!({"sessionId":ROOT}))?;
    Ok(())
}

fn restored(proof: &Retained) -> State {
    let mut next = waiting(proof);
    replay(&mut next, frames(true)).unwrap();
    assert!(
        matches!(next.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if *a==proof.activity)
    );
    assert!(next.matches_replacement(Some(proof)));
    assert_eq!(next.recovered_tree(), proof.tree_summary());
    next
}

fn review(state: &mut State) -> Value {
    let view = state.inspect("owner".into(), 50).unwrap();
    for private in [
        ROOT, MSG, A, B, A_MSG, B_MSG, OUTER_TERM, OUTER_TOOL, INNER_TERM, INNER_TOOL,
    ] {
        assert!(!view.to_string().contains(private));
    }
    view
}
fn token(view: &Value) -> &str {
    view["review"].as_str().unwrap()
}

#[test]
fn r451_every_live_descendant_is_bound_to_its_owner_and_a_new_local_review() {
    let mut old = original();
    let original = review(&mut old);
    assert!(original["tree"].is_null());
    let proof = disconnect(&mut old);
    let bounds = proof.tree_summary().unwrap();
    assert!(bounds.valid());
    assert_eq!(bounds.levels, 2);
    assert_eq!(bounds.root, proof.activity);
    assert_eq!(
        (
            bounds.total.terminals,
            bounds.total.tool_calls,
            bounds.total.subagents
        ),
        (2, 2, 2)
    );
    for (ordinal, method, params) in [
        (3, "session/cancel", json!({"sessionId":A})),
        (4, "session/cancel", json!({"sessionId":B})),
        (
            5,
            "terminal/cancel",
            json!({"sessionId":B,"terminalId":INNER_TERM}),
        ),
        (
            6,
            "tool_call/cancel",
            json!({"sessionId":B,"toolCallId":INNER_TOOL}),
        ),
        (
            1,
            "terminal/cancel",
            json!({"sessionId":ROOT,"terminalId":OUTER_TERM}),
        ),
    ] {
        let mut state = restored(&proof);
        assert!(
            state
                .select(token(&original), ordinal, "owner", 51)
                .is_err()
        );
        let fresh = review(&mut state);
        assert_ne!(token(&fresh), token(&original));
        assert_eq!(fresh["tree"]["version"], 1);
        assert_eq!(fresh["tree"]["nodes"].as_array().unwrap().len(), 6);
        assert_eq!(fresh["tree"]["nodes"][3]["parent"], 3);
        assert_eq!(fresh["tree"]["nodes"][4]["parent"], 4);
        assert_eq!(fresh["tree"]["nodes"][5]["kind"], "toolCall");
        assert!(state.select(token(&fresh), ordinal, "other", 51).is_err());
        let selection = state.select(token(&fresh), ordinal, "owner", 51).unwrap();
        assert_eq!(selection.method, method);
        assert_eq!(selection.params, params);
        assert!(state.current(&selection, 52));
        assert!(!state.current(&selection, 60100));
        assert!(state.select(token(&fresh), ordinal, "owner", 53).is_err());
        let again = review(&mut state);
        assert_eq!(again["tree"]["nodes"][ordinal - 1]["mode"], "requested");
        assert!(state.select(token(&again), ordinal, "owner", 54).is_err());
        assert!(state.drain().is_empty());
    }
}

#[test]
fn r451_a_stopped_child_with_live_descendants_keeps_the_slot_and_full_owner_path() {
    let mut state = restored(&disconnect(&mut original()));
    let old = review(&mut state);
    let selected = state.select(token(&old), 4, "owner", 51).unwrap();
    send(&mut state, B, idle(inner())).unwrap();
    assert!(!state.current(&selected, 52));
    assert!(state.inspect("owner".into(), 53).is_err());
    send(&mut state, A, child(B, idle(inner()))).unwrap();
    let tree = review(&mut state);
    assert_eq!(tree["tree"]["nodes"][3]["mode"], "waiting");
    assert_eq!(tree["items"].as_array().unwrap().len(), 5);
    assert_eq!(tree["items"][3]["parent"], 4);
    assert!(state.select(token(&tree), 4, "owner", 54).is_err());
    let selected_terminal = state.select(token(&tree), 5, "owner", 54).unwrap();
    assert_eq!(selected_terminal.params["sessionId"], B);
    send(&mut state, B, exit(INNER_TERM)).unwrap();
    assert!(state.inspect("owner".into(), 55).is_err());
    let remaining = json!([tool_ref(INNER_TOOL)]);
    send(&mut state, B, idle(remaining.clone())).unwrap();
    send(&mut state, A, child(B, idle(remaining))).unwrap();
    let smaller = review(&mut state);
    assert_eq!(smaller["tree"]["nodes"].as_array().unwrap().len(), 5);
    assert_eq!(smaller["items"].as_array().unwrap().len(), 4);
    assert_eq!(smaller["items"][3]["ordinal"], 6);
    assert!(state.drain().is_empty());
    send(&mut state, B, done(INNER_TOOL)).unwrap();
    for (owner, frame) in [
        (B, idle(json!([]))),
        (A, child(B, idle(json!([])))),
        (A, idle(json!([]))),
        (ROOT, child(A, idle(json!([])))),
    ] {
        send(&mut state, owner, frame).unwrap();
        assert!(state.drain().is_empty());
    }
    let control = json!([terminal_ref(OUTER_TERM), tool_ref(OUTER_TOOL)]);
    send(&mut state, ROOT, idle(control)).unwrap();
    assert!(
        matches!(state.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}]if a.subagents==0)
    );
    assert_eq!(review(&mut state)["items"].as_array().unwrap().len(), 2);
    send(&mut state, ROOT, exit(OUTER_TERM)).unwrap();
    send(&mut state, ROOT, done(OUTER_TOOL)).unwrap();
    assert!(state.drain().is_empty());
    send(&mut state, ROOT, idle(json!([]))).unwrap();
    assert!(matches!(state.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:None},AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn"));
    assert!(state.recovered_tree().is_none());
    assert!(send(&mut state, ROOT, terminal(INNER_TOOL)).is_err());
    state.retain_running();
    state.disconnect();
    assert!(state.lost_background().is_none());
}

#[test]
fn r451_descendant_or_ancestor_capability_changes_invalidate_review_and_queued_controls() {
    let proof = disconnect(&mut original());
    for (owner, update) in [
        (
            ROOT,
            json!({"sessionUpdate":"subagent_update","sessionId":A,"capabilities":{}}),
        ),
        (
            A,
            json!({"sessionUpdate":"subagent_update","sessionId":B,"capabilities":null}),
        ),
        (
            B,
            json!({"sessionUpdate":"tool_call_update","toolCallId":INNER_TOOL,"capabilities":{}}),
        ),
    ] {
        let mut state = restored(&proof);
        let view = review(&mut state);
        let action = state.select(token(&view), 5, "owner", 52).unwrap();
        send(&mut state, owner, update).unwrap();
        assert!(!state.current(&action, 53));
        let latest = review(&mut state);
        assert!(
            latest["tree"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["mode"] == "unavailable")
        );
        assert!(state.select(token(&view), 6, "owner", 54).is_err());
    }
}

#[path = "acp_tree_rejection_tests.rs"]
mod rejection;

#[path = "acp_tree_archive_tests.rs"]
mod mixed_history;
