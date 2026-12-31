//! Mixed trees exercise the production adapter without starting any process.
use super::*;

const CLOSED_ROOT: &str = "old-root-terminal";
const CLOSED_CHILD: &str = "old-child";
const CLOSED_MSG: &str = "old-user-message";
const CLOSED_TOOL: &str = "old-owned-call";
const CLOSED_TERM: &str = "old-owned-terminal";

fn full_root() -> Value {
    let mut rows = outer();
    rows.as_array_mut().unwrap().push(terminal_ref(CLOSED_ROOT));
    rows
}

fn full_inner() -> Value {
    let mut rows = inner();
    rows.as_array_mut().unwrap().push(child_ref(CLOSED_CHILD));
    rows.as_array_mut().unwrap().push(tool_ref(CLOSED_TOOL));
    rows
}

fn descendants() -> Value {
    json!([terminal_ref(CLOSED_TERM)])
}

fn started() -> State {
    let mut state = State::default();
    state.enable_background_tree_history();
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

fn opening(with_root: bool) -> Frames {
    let mut data = vec![];
    if with_root {
        data.push((ROOT, terminal(CLOSED_ROOT)));
    }
    data.extend([
        (ROOT, terminal(OUTER_TERM)),
        (ROOT, tool(OUTER_TOOL)),
        (ROOT, child(A, running(branch()))),
        (A, user(A_MSG)),
        (A, child(B, running(full_inner()))),
        (A, running(branch())),
        (B, user(B_MSG)),
        (B, terminal(INNER_TERM)),
        (B, tool(INNER_TOOL)),
        (B, tool(CLOSED_TOOL)),
        (B, child(CLOSED_CHILD, running(descendants()))),
        (CLOSED_CHILD, user(CLOSED_MSG)),
        (CLOSED_CHILD, terminal(CLOSED_TERM)),
        (CLOSED_CHILD, running(descendants())),
        (B, running(full_inner())),
        (ROOT, idle(if with_root { full_root() } else { outer() })),
    ]);
    data
}

fn ending(with_root: bool) -> Frames {
    let mut data = vec![
        (B, done(CLOSED_TOOL)),
        (CLOSED_CHILD, exit(CLOSED_TERM)),
        (CLOSED_CHILD, idle(json!([]))),
        (B, child(CLOSED_CHILD, idle(json!([])))),
        (B, running(inner())),
        (A, child(B, running(inner()))),
    ];
    if with_root {
        data.extend([(ROOT, exit(CLOSED_ROOT)), (ROOT, idle(outer()))]);
    }
    data
}

fn apply_frames(state: &mut State, updates: Frames) {
    for (session, update) in updates {
        send(state, session, update).unwrap();
    }
}

fn initial(with_root: bool) -> State {
    let mut state = started();
    apply_frames(&mut state, opening(with_root));
    assert!(
        matches!(state.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if a.terminals==1+u32::from(with_root))
    );
    state
}

fn original_mixed(with_root: bool) -> State {
    let mut old = initial(with_root);
    apply_frames(&mut old, ending(with_root));
    if with_root {
        assert!(
            matches!(old.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if a.terminals==1)
        );
    } else {
        assert!(old.drain().is_empty());
    }
    old
}

fn retain(old: &mut State) -> Retained {
    old.retain_running();
    old.disconnect();
    assert!(old.lost_at().is_some());
    old.lost_background().unwrap()
}

fn pending(proof: &Retained) -> State {
    let mut next = State::default();
    next.enable_background_tree_history();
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

fn replacement(with_root: bool) -> Frames {
    let mut frames = vec![(ROOT, user(MSG))];
    if with_root {
        frames.extend([(ROOT, terminal(CLOSED_ROOT)), (ROOT, exit(CLOSED_ROOT))]);
    }
    let direct = [
        (ROOT, terminal(OUTER_TERM)),
        (ROOT, tool(OUTER_TOOL)),
        (ROOT, child(A, running(branch()))),
    ];
    frames.extend(direct.clone());
    frames.push((ROOT, marker()));
    frames.extend(direct);
    frames.extend([
        (A, user(A_MSG)),
        (A, child(B, running(full_inner()))),
        (A, marker()),
        (A, child(B, running(inner()))),
        (A, running(branch())),
        (B, user(B_MSG)),
        (B, terminal(INNER_TERM)),
        (B, tool(INNER_TOOL)),
        (B, tool(CLOSED_TOOL)),
        (B, done(CLOSED_TOOL)),
        (B, child(CLOSED_CHILD, running(descendants()))),
        (B, child(CLOSED_CHILD, idle(json!([])))),
        (B, marker()),
        (B, terminal(INNER_TERM)),
        (B, tool(INNER_TOOL)),
        (B, running(inner())),
        (CLOSED_CHILD, user(CLOSED_MSG)),
        (CLOSED_CHILD, terminal(CLOSED_TERM)),
        (CLOSED_CHILD, exit(CLOSED_TERM)),
        (CLOSED_CHILD, marker()),
        (CLOSED_CHILD, idle(json!([]))),
        (ROOT, idle(outer())),
    ]);
    frames
}

fn attach(proof: &Retained, with_root: bool) -> State {
    let mut state = pending(proof);
    replay(&mut state, replacement(with_root)).unwrap();
    assert!(
        matches!(state.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if *a==proof.activity)
    );
    assert!(state.matches_replacement(Some(proof)));
    assert_eq!(state.recovered_tree(), proof.tree_summary());
    assert!(state.recovered_history().is_none());
    state
}

#[test]
fn r471_all_closed_pairs_are_private_and_only_live_owners_grant_fresh_controls() {
    for with_root in [false, true] {
        let mut old = original_mixed(with_root);
        let before = review(&mut old);
        assert_eq!(before["items"].as_array().unwrap().len(), 6);
        assert_eq!(before["items"][0]["ordinal"], if with_root { 2 } else { 1 });
        let retained = retain(&mut old);
        assert!(retained.tree_history_enabled());
        assert_eq!(retained.prior_activity().len(), usize::from(with_root));
        let summary = retained.tree_summary().unwrap();
        assert!(summary.valid());
        assert_eq!(summary.version, 2);
        assert_eq!(summary.levels, 2);
        assert_eq!(summary.total.subagents, 2);
        let retired = summary.closed.unwrap();
        assert_eq!(retired.original_levels, 3);
        assert_eq!(retired.root.reported, with_root);
        assert_eq!(retired.total.terminals, 1 + u32::from(with_root));
        assert_eq!((retired.total.tool_calls, retired.total.subagents), (1, 1));
        for (index, method, params) in [
            (4, "session/cancel", json!({"sessionId":B})),
            (
                5,
                "terminal/cancel",
                json!({"terminalId":INNER_TERM,"sessionId":B}),
            ),
            (
                6,
                "tool_call/cancel",
                json!({"toolCallId":INNER_TOOL,"sessionId":B}),
            ),
        ] {
            let mut state = attach(&retained, with_root);
            assert!(state.select(token(&before), index, "owner", 52).is_err());
            let fresh = review(&mut state);
            assert_eq!(fresh["tree"]["version"], 2);
            assert_eq!(fresh["tree"]["closed"], json!(retired));
            assert_eq!(fresh["tree"]["nodes"].as_array().unwrap().len(), 6);
            assert_eq!(fresh["items"].as_array().unwrap().len(), 6);
            assert_eq!(fresh["tree"]["nodes"][4]["parent"], 4);
            assert!(!fresh.to_string().contains("old-"));
            assert!(
                state
                    .select(token(&fresh), index, "replacement", 53)
                    .is_err()
            );
            assert!(state.select(token(&fresh), 7, "owner", 53).is_err());
            let selected = state.select(token(&fresh), index, "owner", 54).unwrap();
            assert_eq!(selected.method, method);
            assert_eq!(selected.params, params);
            assert!(state.current(&selected, 55));
            assert!(state.select(token(&fresh), index, "owner", 56).is_err());
            send(
                &mut state,
                A,
                json!({"sessionUpdate":"subagent_update","sessionId":B,"capabilities":{}}),
            )
            .unwrap();
            assert!(!state.current(&selected, 57));
            let current = review(&mut state);
            assert_eq!(current["tree"]["nodes"][3]["mode"], "unavailable");
        }
    }
}

#[test]
fn r471_retained_owners_keep_running_descendants_until_last_actual_exit() {
    let proof = retain(&mut original_mixed(true));
    let mut next = attach(&proof, true);
    let original = review(&mut next);
    let prior = next.select(token(&original), 4, "owner", 51).unwrap();
    send(&mut next, B, idle(inner())).unwrap();
    assert!(!next.current(&prior, 52));
    assert!(next.inspect("owner".into(), 53).is_err());
    send(&mut next, A, child(B, idle(inner()))).unwrap();
    let view = review(&mut next);
    assert_eq!(view["tree"]["nodes"][3]["mode"], "waiting");
    assert_eq!(view["items"].as_array().unwrap().len(), 5);
    assert!(next.select(token(&view), 4, "owner", 55).is_err());
    let selected = next.select(token(&view), 5, "owner", 56).unwrap();
    assert_eq!(selected.params["sessionId"], B);
    for (sid, update) in [
        (B, exit(INNER_TERM)),
        (B, done(INNER_TOOL)),
        (B, idle(json!([]))),
        (A, child(B, idle(json!([])))),
        (A, idle(json!([]))),
        (ROOT, child(A, idle(json!([])))),
    ] {
        send(&mut next, sid, update).unwrap();
        assert!(next.drain().is_empty());
    }
    send(
        &mut next,
        ROOT,
        idle(json!([terminal_ref(OUTER_TERM), tool_ref(OUTER_TOOL)])),
    )
    .unwrap();
    assert!(
        matches!(next.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if a.subagents==0)
    );
    assert_eq!(review(&mut next)["items"].as_array().unwrap().len(), 2);
    apply_frames(
        &mut next,
        vec![
            (ROOT, exit(OUTER_TERM)),
            (ROOT, done(OUTER_TOOL)),
            (ROOT, idle(json!([]))),
        ],
    );
    assert!(matches!(next.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:None},AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn"));
    assert!(next.recovered_tree().is_none());
    assert!(send(&mut next, ROOT, terminal(CLOSED_TOOL)).is_err());
}

#[test]
fn r471_old_tree_and_direct_history_do_not_authorize_a_combined_replay() {
    let mixed = retain(&mut original_mixed(true));
    let mut old = start(true);
    apply_frames(&mut old, opening(true));
    old.drain();
    apply_frames(&mut old, ending(true));
    old.drain();
    old.retain_running();
    assert!(old.lost_background().is_none());
    for nested in [true, false] {
        let mut state = State::default();
        if nested {
            state.enable_background_tree();
        } else {
            state.enable_background_history();
        }
        state.expect_ordered(MSG, &[]).unwrap();
        assert!(state.expect_background(mixed.clone()).is_err());
    }
    let legacy = disconnect(&mut original());
    let mut state = State::default();
    state.enable_background_tree_history();
    state.expect_ordered(MSG, &[]).unwrap();
    assert!(state.expect_background(legacy).is_err());
}

#[test]
fn r471_history_opt_in_preserves_a_fully_live_tree_with_no_invented_completed_objects() {
    let mut old = started();
    apply_frames(&mut old, frames(false));
    old.drain();
    let retained = retain(&mut old);
    assert!(retained.tree_history_enabled());
    let mut next = pending(&retained);
    replay(&mut next, frames(true)).unwrap();
    next.drain();
    let live = review(&mut next);
    assert_eq!(live["tree"]["version"], 1);
    assert!(live["tree"].get("closed").is_none());
    assert_eq!(live["items"].as_array().unwrap().len(), 6);
}

#[path = "acp_tree_archive_rejection_tests.rs"]
mod rejection;
#[path = "acp_tree_root_tests.rs"]
mod root_history;
