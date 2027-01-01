//! Genuine protocol state transitions. All native identities here are
//! disposable and must remain inside the in-memory actor.
use super::*;

const PAST_TERM: &str = "ended-terminal";
const PAST_TOOL: &str = "ended-tool";
const PAST_CHILD: &str = "ended-child";
const CHILD_MSG: &str = "ended-child-message";
type Updates = Vec<(&'static str, Value)>;

fn opened() -> Updates {
    let mut term = terminal();
    term["terminalId"] = json!(PAST_TERM);
    let mut work = tool();
    work["toolCallId"] = json!(PAST_TOOL);
    let mut sub = child();
    sub["sessionId"] = json!(PAST_CHILD);
    vec![
        (ROOT, term),
        (ROOT, work),
        (ROOT, sub),
        (PAST_CHILD, user(CHILD_MSG)),
        (PAST_CHILD, direct()),
    ]
}

fn closed() -> Updates {
    vec![
        (
            ROOT,
            json!({"sessionUpdate":"terminal_update","terminalId":PAST_TERM,"exitStatus":{"exitCode":7}}),
        ),
        (
            ROOT,
            json!({"sessionUpdate":"tool_call_update","toolCallId":PAST_TOOL,"status":"failed"}),
        ),
        (PAST_CHILD, ended()),
        (
            ROOT,
            json!({"sessionUpdate":"subagent_update","sessionId":PAST_CHILD,
            "state":{"state":"idle","stopReason":"end_turn","background":[]}}),
        ),
        (ROOT, snapshot()),
    ]
}

fn full() -> Value {
    let mut view = snapshot();
    view["background"].as_array_mut().unwrap().extend([
        json!({"type":"terminal","terminalId":PAST_TERM}),
        json!({"type":"tool_call","toolCallId":PAST_TOOL}),
        json!({"type":"subagent","sessionId":PAST_CHILD}),
    ]);
    view
}

fn started(allow_history: bool) -> State {
    let mut old = State::default();
    if allow_history {
        old.enable_background_history()
    } else {
        old.enable_background_resume()
    }
    old.begin(3, "session/prompt", &json!({"sessionId":ROOT}), Some(ROOT))
        .unwrap();
    old.accept(&json!({"messageId":MSG})).unwrap();
    send(&mut old, ROOT, user(MSG)).unwrap();
    send(&mut old, ROOT, direct()).unwrap();
    assert!(matches!(
        old.drain().as_slice(),
        [AdapterEvent::ForegroundRunning]
    ));
    old
}

fn live(allow_history: bool) -> State {
    let mut old = started(allow_history);
    let mut updates = opened();
    let mut current = frames(false);
    current.pop();
    updates.extend(current);
    updates.push((ROOT, full()));
    for (sid, frame) in updates {
        send(&mut old, sid, frame).unwrap();
    }
    assert!(matches!(old.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:Some(a)}] if a.terminals==2 && a.tool_calls==2 && a.subagents==2));
    old
}

fn advance(old: &mut State, updates: Updates) {
    for (sid, frame) in updates {
        send(old, sid, frame).unwrap();
    }
    old.drain();
}

fn retained() -> State {
    let mut old = live(true);
    advance(&mut old, closed());
    old
}

fn begin(proof: &Retained) -> State {
    let mut next = State::default();
    next.enable_background_history();
    next.expect_ordered(MSG, &[]).unwrap();
    next.expect_background(proof.clone()).unwrap();
    next.begin(
        9,
        "session/resume",
        &json!({"sessionId":ROOT,"replayFrom":{"type":"start"},"mcpServers":[]}),
        None,
    )
    .unwrap();
    next
}

fn replay_frames() -> Updates {
    let start = opened();
    let stop = closed();
    let mut updates = vec![
        (ROOT, user(MSG)),
        start[0].clone(),
        stop[0].clone(),
        start[1].clone(),
        stop[1].clone(),
        start[2].clone(),
        stop[3].clone(),
        (ROOT, marker()),
        start[3].clone(),
        (PAST_CHILD, marker()),
        stop[2].clone(),
    ];
    updates.extend(frames(true));
    updates
}

fn restored(proof: &Retained) -> State {
    let mut next = begin(proof);
    replay(&mut next, replay_frames()).unwrap();
    assert!(
        matches!(next.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}] if *a==proof.activity)
    );
    assert!(next.matches_replacement(Some(proof)));
    assert!(next.protecting_background());
    let ended = next.recovered_history().unwrap();
    assert_eq!(
        (ended.terminals, ended.tool_calls, ended.subagents),
        (1, 1, 1)
    );
    next
}

#[test]
fn r441_mixed_recovery_reauthorizes_only_the_exact_survivors_and_never_exposes_history() {
    let mut old = retained();
    let prior = old.inspect("owner".into(), 10).unwrap();
    assert_eq!(prior["items"].as_array().unwrap().len(), 3);
    assert_eq!(prior["items"][0]["ordinal"], 4);
    let proof = disconnect(&mut old);
    assert_eq!(proof.prior_activity().len(), 1);
    assert_eq!(proof.prior_activity()[0].terminals, 2);
    assert_eq!(proof.activity.terminals, 1);
    let mut next = restored(&proof);
    assert!(
        next.select(prior["review"].as_str().unwrap(), 1, "owner", 11)
            .is_err()
    );
    let fresh = next.inspect("owner".into(), 12).unwrap();
    for private in [
        TERM, TOOL, CHILD, PAST_TERM, PAST_TOOL, PAST_CHILD, CHILD_MSG, MSG,
    ] {
        assert!(!fresh.to_string().contains(private));
    }
    assert_eq!(fresh["items"].as_array().unwrap().len(), 3);
    let token = fresh["review"].as_str().unwrap();
    assert_ne!(prior["review"], fresh["review"]);
    assert!(next.select(token, 4, "owner", 13).is_err());
    assert!(next.select(token, 1, "other", 13).is_err());
    let control = next.select(token, 1, "owner", 13).unwrap();
    assert_eq!(control.params["terminalId"], TERM);
    assert!(next.select(token, 1, "owner", 13).is_err());
    assert!(next.drain().is_empty());
    assert!(send(&mut next, ROOT, ended()).is_err());
}

#[test]
fn r441_retirement_requires_original_live_membership_typed_final_states_and_no_attempted_cancel() {
    for fault in [
        "old-pin",
        "cancel-completed",
        "cancel-live",
        "absent-exit",
        "bad-exit",
        "mixed-exit",
        "no-tool-end",
        "tool-paused",
        "no-child",
        "no-parent",
        "child-drift",
        "child-busy",
        "child-nested",
        "outcome-twice",
        "still-listed",
        "resurrect",
        "swap",
        "unknown-stop",
    ] {
        let mut old = live(fault != "old-pin");
        let mut updates = closed();
        match fault {
            "old-pin" => {}
            "cancel-completed" | "cancel-live" => {
                let review = old.inspect("owner".into(), 10).unwrap();
                old.select(
                    review["review"].as_str().unwrap(),
                    if fault == "cancel-live" { 4 } else { 1 },
                    "owner",
                    11,
                )
                .unwrap();
            }
            "absent-exit" => {
                updates.remove(0);
            }
            "bad-exit" => updates[0].1["exitStatus"] = json!({}),
            "mixed-exit" => updates[0].1["exitStatus"]["signal"] = json!("term"),
            "no-tool-end" => {
                updates.remove(1);
            }
            "tool-paused" => updates[1].1["status"] = json!("paused"),
            "no-child" => {
                updates.remove(2);
            }
            "no-parent" => {
                updates.remove(3);
            }
            "child-drift" => updates[2].1["stopReason"] = json!("cancelled"),
            "child-busy" => updates[2].1 = direct(),
            "child-nested" => {
                updates[2].1["background"] = json!([{"type":"terminal","terminalId":"nested"}])
            }
            "outcome-twice" => updates.insert(1, updates[0].clone()),
            "still-listed" => updates[4].1 = full(),
            "resurrect" => updates.push(opened()[0].clone()),
            "swap" => updates[4].1["background"][0]["terminalId"] = json!("unknown"),
            "unknown-stop" => updates[4].1["stopReason"] = json!("unverified"),
            _ => unreachable!(),
        }
        advance(&mut old, updates);
        old.retain_running();
        old.disconnect();
        assert!(old.lost_message().is_none(), "{fault}");
        assert!(old.lost_background().is_none(), "{fault}");
    }
}

#[test]
fn r441_a_mixed_proof_cannot_be_used_on_an_old_policy_or_a_different_root_turn() {
    let proof = disconnect(&mut retained());
    let mut old_policy = State::default();
    old_policy.enable_background_resume();
    old_policy.expect_ordered(MSG, &[]).unwrap();
    assert!(old_policy.expect_background(proof.clone()).is_err());
    let mut other = State::default();
    other.enable_background_history();
    other.expect_ordered("different", &[]).unwrap();
    assert!(other.expect_background(proof).is_err());
}

#[test]
fn r441_replay_must_reproduce_every_final_outcome_and_a_fresh_exact_live_set() {
    let proof = disconnect(&mut retained());
    for fault in [
        "missing-open",
        "missing-exit",
        "different-code",
        "conflicting-exit",
        "conflicting-class",
        "conflicting-row",
        "different-signal",
        "both",
        "different-outcome",
        "wrong-id",
        "swap-role",
        "typed-alias",
        "duplicate-end",
        "before-turn",
        "late-history",
        "extra",
        "child-message",
        "missing-mirror",
        "missing-barrier",
        "duplicate-barrier",
        "child-reason",
        "child-busy",
        "child-history-state",
        "child-descendant",
        "omit-current-child",
        "child-after-close",
        "live-no-control",
        "historical-control",
        "equal-count",
        "retired-live",
        "retired-listed",
    ] {
        let mut next = begin(&proof);
        let mut updates = replay_frames();
        match fault {
            "missing-open" => {
                updates.remove(1);
            }
            "missing-exit" => {
                updates.remove(2);
            }
            "conflicting-exit" => updates[2].1["exitStatus"]["status"] = json!("completed"),
            "conflicting-class" => updates[4].1["exitStatus"] = json!({"exitCode":1}),
            "conflicting-row" => updates[17].1["background"][0]["status"] = json!("failed"),
            "different-code" => updates[2].1["exitStatus"]["exitCode"] = json!(0),
            "different-signal" => updates[2].1["exitStatus"] = json!({"signal":"term"}),
            "both" => updates[2].1["exitStatus"]["signal"] = json!("term"),
            "different-outcome" => updates[4].1["status"] = json!("completed"),
            "wrong-id" => updates[2].1["terminalId"] = json!("unknown"),
            "swap-role" => updates[1].1["terminalId"] = json!(PAST_TOOL),
            "typed-alias" => updates[1].1["toolCallId"] = json!(PAST_TERM),
            "duplicate-end" => updates.insert(3, updates[2].clone()),
            "before-turn" => updates.swap(0, 1),
            "late-history" => updates.swap(6, 7),
            "extra" => updates.insert(
                7,
                (
                    ROOT,
                    json!({"sessionUpdate":"terminal_update","terminalId":"extra"}),
                ),
            ),
            "child-message" => updates[8].1 = user("changed"),
            "missing-mirror" => {
                updates.remove(6);
            }
            "missing-barrier" => {
                updates.remove(9);
            }
            "duplicate-barrier" => updates.insert(10, (PAST_CHILD, marker())),
            "child-reason" => updates[10].1["stopReason"] = json!("cancelled"),
            "child-busy" => updates[10].1 = direct(),
            "child-history-state" => updates.swap(9, 10),
            "child-descendant" => {
                updates[10].1["background"] = json!([{"type":"terminal","terminalId":"nested"}])
            }
            "omit-current-child" => {
                updates.remove(10);
            }
            "child-after-close" => updates.insert(11, (PAST_CHILD, user(CHILD_MSG))),
            "live-no-control" => updates[11].1["capabilities"] = Value::Null,
            "historical-control" => {
                let item = updates.remove(11);
                updates.insert(7, item);
            }
            "equal-count" => {
                updates[11].1["terminalId"] = json!("swap");
                updates[17].1["background"][0]["terminalId"] = json!("swap");
            }
            "retired-live" => updates.insert(12, opened()[0].clone()),
            "retired-listed" => updates[17].1["background"][0]["terminalId"] = json!(PAST_TERM),
            _ => unreachable!(),
        }
        assert!(replay(&mut next, updates).is_err(), "{fault}");
        assert!(!next.attached());
        assert!(next.drain().is_empty());
    }
}

fn finish_all(next: &mut State) {
    for (sid, item) in [
        (ROOT, exit()),
        (ROOT, finish()),
        (CHILD, ended()),
        (
            ROOT,
            json!({"sessionUpdate":"subagent_update","sessionId":CHILD,
            "state":{"state":"idle","stopReason":"end_turn","background":[]}}),
        ),
    ] {
        send(next, sid, item).unwrap();
        assert!(next.drain().is_empty());
    }
    send(next, ROOT, ended()).unwrap();
    assert!(
        matches!(next.drain().as_slice(),[AdapterEvent::AcpBackground{activity:None}, AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn")
    );
    assert!(!next.protecting_background());
}

#[test]
fn r441_release_needs_each_survivor_and_the_complete_empty_root_and_forbids_native_id_reuse() {
    let proof = disconnect(&mut retained());
    for released in [false, true] {
        for (owner, update) in [
            opened()[0].clone(),
            opened()[1].clone(),
            opened()[2].clone(),
            (PAST_CHILD, user("reused")),
            (
                ROOT,
                json!({"sessionUpdate":"tool_call_update","toolCallId":PAST_TERM,"status":"in_progress"}),
            ),
            (ROOT, full()),
        ] {
            let mut next = restored(&proof);
            if released {
                finish_all(&mut next);
            }
            assert!(send(&mut next, owner, update).is_err());
        }
    }
    let mut next = restored(&proof);
    finish_all(&mut next);
    next.retain_running();
    next.disconnect();
    assert!(next.lost_message().is_none());
}

#[test]
fn r441_multiple_proven_removals_retain_each_aggregate_in_order() {
    let mut old = live(true);
    let mut frames = closed();
    let mut first = full();
    first["background"].as_array_mut().unwrap().remove(3);
    frames.insert(1, (ROOT, first));
    for (session, item) in frames {
        send(&mut old, session, item).unwrap();
        old.drain();
    }
    let proof = disconnect(&mut old);
    let counts = proof.prior_activity();
    assert_eq!(counts.len(), 2);
    assert_eq!((counts[0].terminals, counts[1].terminals), (2, 1));
    assert_eq!(counts[1].tool_calls, 2);
    let mut next = restored(&proof);
    finish_all(&mut next);
}

#[test]
fn r441_signal_and_cancelled_outcomes_are_distinct_and_must_be_replayed_verbatim() {
    let mut old = live(true);
    let mut updates = closed();
    updates[0].1["exitStatus"] = json!({"signal":"TERM"});
    updates[1].1["status"] = json!("cancelled");
    updates[2].1["stopReason"] = json!("cancelled");
    updates[3].1["state"]["stopReason"] = json!("cancelled");
    advance(&mut old, updates);
    let proof = disconnect(&mut old);
    let mut wire = replay_frames();
    wire[2].1["exitStatus"] = json!({"signal":"TERM"});
    wire[4].1["status"] = json!("cancelled");
    wire[6].1["state"]["stopReason"] = json!("cancelled");
    wire[10].1["stopReason"] = json!("cancelled");
    let mut next = begin(&proof);
    replay(&mut next, wire.clone()).unwrap();
    next.drain();
    assert!(next.matches_replacement(Some(&proof)));
    wire[2].1["exitStatus"] = json!({"signal":"term"});
    assert!(replay(&mut begin(&proof), wire).is_err());
}

#[path = "acp_history_limit_tests.rs"]
mod limits;

#[test]
fn r2396_recovered_direct_counts_exclude_withdrawn_controls_until_a_fresh_decision() {
    let mut next = restored(&disconnect(&mut retained()));
    let initial = next.inspect("owner".into(), 20).unwrap();
    assert!(initial.get("unavailable").is_none());
    let mut revoke = terminal();
    revoke["capabilities"] = Value::Null;
    send(&mut next, ROOT, revoke).unwrap();
    assert!(next.drain().is_empty());
    assert!(
        next.select(initial["review"].as_str().unwrap(), 2, "owner", 21)
            .is_err()
    );
    let changed = next.inspect("owner".into(), 22).unwrap();
    assert_eq!(
        changed["unavailable"],
        json!({"reported":true,"terminals":1,"toolCalls":0,"subagents":0,"other":0})
    );
    assert_eq!(
        changed["items"],
        json!([
            {"kind":"toolCall","ordinal":2,"parent":0,"attempted":false},
            {"kind":"subagent","ordinal":3,"parent":0,"attempted":false}
        ])
    );
    for private in [
        TERM, TOOL, CHILD, PAST_TERM, PAST_TOOL, PAST_CHILD, CHILD_MSG, MSG,
    ] {
        assert!(!changed.to_string().contains(private));
    }
    let token = changed["review"].as_str().unwrap();
    assert!(next.select(token, 1, "owner", 23).is_err());
    assert!(next.select(token, 2, "another", 23).is_err());
    let selected = next.select(token, 2, "owner", 23).unwrap();
    assert_eq!(selected.params["toolCallId"], TOOL);
    let requested = next.inspect("owner".into(), 24).unwrap();
    assert_eq!(requested["items"][0]["attempted"], true);
    assert_eq!(requested["unavailable"], changed["unavailable"]);
    send(&mut next, ROOT, terminal()).unwrap();
    assert!(!next.current(&selected, 25));
    assert!(
        next.select(requested["review"].as_str().unwrap(), 3, "owner", 25)
            .is_err()
    );
    let fresh = next.inspect("owner".into(), 26).unwrap();
    assert!(fresh.get("unavailable").is_none());
    assert_eq!(fresh["items"][1]["attempted"], true);
    let review = fresh["review"].as_str().unwrap();
    assert!(next.select(review, 2, "owner", 27).is_err());
    assert!(next.select(review, 1, "owner", 27).is_ok());
}

#[test]
fn r2397_recovered_direct_counts_follow_root_removals_without_releasing_a_held_slot() {
    let mut next = restored(&disconnect(&mut retained()));
    send(&mut next, ROOT, exit()).unwrap();
    send(&mut next, ROOT, finish()).unwrap();
    let mut revoke = child();
    revoke["capabilities"] = json!({});
    send(&mut next, ROOT, revoke).unwrap();
    assert!(next.drain().is_empty());
    let pending = next.inspect("owner".into(), 20).unwrap();
    assert_eq!(pending["items"], json!([]));
    assert_eq!(
        pending["unavailable"],
        json!({"reported":true,"terminals":1,"toolCalls":1,"subagents":1,"other":0})
    );
    for n in 1..=3 {
        assert!(
            next.select(pending["review"].as_str().unwrap(), n, "owner", 21)
                .is_err()
        );
    }
    let mut smaller = snapshot();
    smaller["background"] = json!([{"type":"subagent","sessionId":CHILD}]);
    send(&mut next, ROOT, smaller).unwrap();
    assert!(
        matches!(next.drain().as_slice(), [AdapterEvent::AcpBackground{activity:Some(a)}]
        if a.terminals == 0 && a.tool_calls == 0 && a.subagents == 1)
    );
    let reduced = next.inspect("owner".into(), 22).unwrap();
    assert_eq!(reduced["items"], json!([]));
    assert_eq!(
        reduced["unavailable"],
        json!({
            "reported":true,"terminals":0,"toolCalls":0,"subagents":1,"other":0
        })
    );
    assert!(next.protecting_background());
    assert_eq!(next.recovered_history().unwrap().terminals, 1);
    send(&mut next, ROOT, child()).unwrap();
    let restored = next.inspect("owner".into(), 23).unwrap();
    assert!(restored.get("unavailable").is_none());
    assert_eq!(
        restored["items"],
        json!([
            {"kind":"subagent","ordinal":3,"parent":0,"attempted":false}
        ])
    );
    assert!(
        next.select(restored["review"].as_str().unwrap(), 3, "owner", 24)
            .is_ok()
    );
}
