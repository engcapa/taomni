use super::super::*;

const ROOT: &str = "root";
const MSG: &str = "accepted";
const TERM: &str = "private-terminal";
const TOOL: &str = "private-tool";
const CHILD: &str = "private-child";

fn terminal() -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":TERM,"capabilities":{"cancel":{}}})
}

fn tool() -> Value {
    json!({"sessionUpdate":"tool_call_update","toolCallId":TOOL,
        "status":"in_progress","capabilities":{"cancel":{}}})
}

fn child() -> Value {
    json!({"sessionUpdate":"subagent_update","sessionId":CHILD,"capabilities":{"cancel":{}},
        "state":{"state":"running","background":[]}})
}

fn direct() -> Value {
    json!({"sessionUpdate":"state_update","state":"running","background":[]})
}

fn marker() -> Value {
    json!({"sessionUpdate":"replay_complete"})
}

fn user(id: &str) -> Value {
    json!({"sessionUpdate":"user_message","messageId":id})
}

fn snapshot() -> Value {
    json!({"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[
        {"type":"terminal","terminalId":TERM},{"type":"tool_call","toolCallId":TOOL},{"type":"subagent","sessionId":CHILD}]})
}

fn frames(resume: bool) -> Vec<(&'static str, Value)> {
    let mut updates = vec![(ROOT, terminal()), (ROOT, tool()), (ROOT, child())];
    updates.push((CHILD, user("child-turn")));
    if resume {
        updates.push((CHILD, marker()));
    }
    updates.extend([(CHILD, direct()), (ROOT, snapshot())]);
    updates
}

fn send(s: &mut State, session: &str, update: Value) -> Result<(), OrchestrationError> {
    let bound = s.opening.is_none().then_some(ROOT);
    s.observe(&json!({"sessionId":session,"update":update}), bound)
}

fn original(enabled: bool) -> State {
    let mut s = State::default();
    if enabled {
        s.enable_background_resume();
    }
    s.begin(3, "session/prompt", &json!({"sessionId":ROOT}), Some(ROOT))
        .unwrap();
    s.accept(&json!({"messageId":MSG})).unwrap();
    send(&mut s, ROOT, user(MSG)).unwrap();
    send(&mut s, ROOT, direct()).unwrap();
    assert!(matches!(
        s.drain().as_slice(),
        [AdapterEvent::ForegroundRunning]
    ));
    s
}

fn active() -> State {
    let mut s = original(true);
    for (session, u) in frames(false) {
        send(&mut s, session, u).unwrap();
    }
    assert!(matches!(
        s.drain().as_slice(),
        [AdapterEvent::AcpBackground { activity: Some(_) }]
    ));
    s
}

fn disconnect(s: &mut State) -> Retained {
    s.retain_running();
    assert!(s.lost_at().is_none());
    assert!(s.lost_background().is_none());
    s.disconnect();
    assert!(s.lost_at().is_some());
    assert_eq!(s.lost_message().as_deref(), Some(MSG));
    assert_eq!(s.prior_messages(1, MSG).unwrap().len(), 0);
    s.lost_background().unwrap()
}

fn waiting(proof: &Retained) -> State {
    let mut next = State::default();
    next.enable_background_resume();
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

fn replay(next: &mut State, updates: Vec<(&str, Value)>) -> Result<(), OrchestrationError> {
    for (session, u) in updates {
        send(next, session, u)?;
        assert!(next.drain().is_empty());
        assert!(!next.can_request());
    }
    next.complete_open(9, &json!({"sessionId":ROOT}))?;
    Ok(())
}

fn replacement(proof: &Retained) -> State {
    let mut next = waiting(proof);
    let mut updates = vec![(ROOT, user(MSG)), (ROOT, marker())];
    updates.extend(frames(true));
    replay(&mut next, updates).unwrap();
    assert!(matches!(next.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:Some(a)}] if *a==proof.activity));
    assert!(next.matches_replacement(Some(proof)));
    assert!(!next.matches_replacement(None));
    assert!(next.protecting_background());
    next
}

fn ended() -> Value {
    json!({"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]})
}

fn exit() -> Value {
    json!({"sessionUpdate":"terminal_update","terminalId":TERM,"exitStatus":{"exitCode":0}})
}

fn finish() -> Value {
    json!({"sessionUpdate":"tool_call_update","toolCallId":TOOL,"status":"completed"})
}

#[test]
fn r401_confirmed_replay_holds_the_slot_until_each_entity_ends_and_the_root_clears_it() {
    let mut old = active();
    let old_review = old.inspect("owner".into(), 10).unwrap();
    let proof = disconnect(&mut old);
    assert!(proof.belongs_to(ROOT) && !proof.belongs_to(CHILD));
    let mut next = replacement(&proof);
    assert!(next.drain().is_empty());
    assert!(!next.can_request());
    assert!(next.inspect_interrupt("owner".into(), 11).is_err());
    assert!(
        next.begin(10, "session/prompt", &json!({"sessionId":ROOT}), Some(ROOT))
            .is_err()
    );
    assert!(
        next.select(old_review["review"].as_str().unwrap(), 1, "owner", 11)
            .is_err()
    );
    let fresh = next.inspect("owner".into(), 12).unwrap();
    assert_ne!(fresh["review"], old_review["review"]);
    assert_eq!(fresh["items"].as_array().unwrap().len(), 3);
    for hidden in [TERM, TOOL, CHILD, MSG] {
        assert!(!fresh.to_string().contains(hidden));
    }
    send(&mut next, ROOT, exit()).unwrap();
    let mut fewer = snapshot();
    fewer["background"].as_array_mut().unwrap().remove(0);
    send(&mut next, ROOT, fewer).unwrap();
    assert!(
        matches!(next.drain().as_slice(),[AdapterEvent::AcpBackground{activity:Some(a)}]
        if a.terminals==0 && a.tool_calls==1 && a.subagents==1)
    );
    assert!(!next.matches_replacement(Some(&proof)));
    send(&mut next, ROOT, finish()).unwrap();
    send(&mut next, CHILD, ended()).unwrap();
    send(
        &mut next,
        ROOT,
        json!({"sessionUpdate":"subagent_update","sessionId":CHILD,
        "state":{"state":"idle","stopReason":"end_turn","background":[]}}),
    )
    .unwrap();
    assert!(next.drain().is_empty());
    send(&mut next, ROOT, ended()).unwrap();
    assert!(matches!(next.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:None},AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn"));
    assert!(!next.protecting_background());
    assert!(next.drain().is_empty());
    next.retain_running();
    next.disconnect();
    assert!(next.lost_message().is_none());
}

#[test]
fn r401_old_pins_missing_observations_and_attempted_cancellation_do_not_admit_recovery() {
    for defect in [
        "disabled",
        "no-tool",
        "no-child",
        "nested",
        "missing-cap",
        "cancel",
        "foreign",
        "unknown",
        "different-end",
        "ended",
        "type-collision",
        "extra-foreign",
        "no-child-message",
    ] {
        let mut s = original(defect != "disabled");
        let mut updates = frames(false);
        match defect {
            "no-tool" => {
                updates.remove(1);
            }
            "no-child" => {
                updates.remove(4);
            }
            "nested" => {
                updates[4].1["background"] = json!([{"type":"terminal","terminalId":"nested"}])
            }
            "missing-cap" => updates[1].1["capabilities"] = json!({}),
            "foreign" => updates[0].0 = "elsewhere",
            "unknown" => updates[5].1["background"][0]["type"] = json!("new-kind"),
            "different-end" => updates[5].1["stopReason"] = json!("cancelled"),
            "ended" => updates.insert(0, (ROOT, exit())),
            "extra-foreign" => updates.insert(0, ("foreign", terminal())),
            "no-child-message" => {
                updates.remove(3);
            }
            "type-collision" => {
                updates[1].1["toolCallId"] = json!(TERM);
                updates[5].1["background"][1]["toolCallId"] = json!(TERM);
            }
            _ => {}
        }
        for (owner, frame) in updates {
            send(&mut s, owner, frame).unwrap();
        }
        s.drain();
        if defect == "cancel" {
            let review = s.inspect("cancel".into(), 20).unwrap();
            s.select(review["review"].as_str().unwrap(), 1, "cancel", 21)
                .unwrap();
        }
        s.retain_running();
        s.disconnect();
        assert!(s.lost_message().is_none(), "{defect}");
        assert!(s.lost_background().is_none(), "{defect}");
    }
}

#[test]
fn r401_recovery_requires_current_authority_and_exact_typed_members_even_with_equal_counts() {
    let proof = disconnect(&mut active());
    for defect in [
        "id",
        "class",
        "dual-id",
        "child-marker",
        "child-turn",
        "duplicate-child-turn",
        "child-live-user",
        "root-live-user",
        "no-child-state",
        "history-only",
        "retired",
        "child-idle",
        "no-cancel",
        "paused",
        "before-root",
        "no-parent",
        "foreign",
        "unknown",
        "other-user",
        "wrong-reason",
        "empty",
        "different-child",
        "extra",
        "running",
        "long",
    ] {
        let mut s = waiting(&proof);
        let mut history = vec![(ROOT, user(MSG)), (ROOT, marker())];
        let mut updates = frames(true);
        match defect {
            "id" => {
                updates[0].1["terminalId"] = json!("replacement");
                updates[6].1["background"][0]["terminalId"] = json!("replacement");
            }
            "class" => {
                updates[0].1["terminalId"] = json!(TOOL);
                updates[1].1["toolCallId"] = json!(TERM);
            }
            "dual-id" => updates[6].1["background"][0]["toolCallId"] = json!(TERM),
            "child-turn" => updates[3].1 = user("new-turn"),
            "duplicate-child-turn" => updates.insert(4, (CHILD, user("child-turn"))),
            "child-live-user" => updates.insert(5, (CHILD, user("child-turn"))),
            "root-live-user" => updates.insert(5, (ROOT, user(MSG))),
            "child-marker" => {
                updates.remove(4);
            }
            "no-child-state" => {
                updates.remove(5);
            }
            "history-only" => history.insert(1, updates.remove(0)),
            "retired" => history.insert(1, (ROOT, finish())),
            "child-idle" => updates[5].1 = ended(),
            "no-cancel" => updates[0].1["capabilities"] = Value::Null,
            "paused" => updates[1].1["status"] = json!("paused"),
            "before-root" => {
                history.remove(1);
            }
            "no-parent" => {
                updates.remove(2);
            }
            "foreign" => updates[1].0 = "other",
            "unknown" => updates[6].1["background"][2]["type"] = json!("unknown"),
            "other-user" => history.insert(0, (ROOT, user("earlier"))),
            "wrong-reason" => updates[6].1["stopReason"] = json!("cancelled"),
            "empty" => updates[6].1 = ended(),
            "different-child" => updates[2].1["sessionId"] = json!("peer-child"),
            "extra" => updates.push((ROOT, snapshot())),
            "running" => updates[6].1["state"] = json!("running"),
            "long" => updates[2].1["sessionId"] = json!("c".repeat(257)),
            _ => unreachable!(),
        }
        history.extend(updates);
        assert!(replay(&mut s, history).is_err(), "{defect}");
        assert!(!s.attached());
        assert!(s.drain().is_empty());
    }
}

#[test]
fn r401_omission_reuse_wrong_session_and_mismatched_child_completion_cannot_release_work() {
    let proof = disconnect(&mut active());
    for bad in [
        "omit",
        "missing-list",
        "terminal",
        "dual",
        "foreign",
        "new",
        "child",
        "again",
        "wrong-turn",
        "no-mirror",
        "new-child-turn",
        "new-root-turn",
        "signal",
    ] {
        let mut s = replacement(&proof);
        let result = match bad {
            "omit" => send(&mut s, ROOT, ended()),
            "missing-list" => send(
                &mut s,
                ROOT,
                json!({"sessionUpdate":"state_update","state":"idle"}),
            ),
            "terminal" => send(
                &mut s,
                ROOT,
                json!({"sessionUpdate":"terminal_update","terminalId":TERM,"exitStatus":{}}),
            ),
            "dual" => send(
                &mut s,
                ROOT,
                json!({"sessionUpdate":"terminal_update","terminalId":TERM,"exitStatus":{"exitCode":0,"signal":"term"}}),
            ),
            "signal" => send(
                &mut s,
                ROOT,
                json!({"sessionUpdate":"terminal_update","terminalId":TERM,"exitStatus":{"signal":""}}),
            ),
            "foreign" => send(&mut s, "another", exit()),
            "new" => send(
                &mut s,
                ROOT,
                json!({"sessionUpdate":"terminal_update","terminalId":"new"}),
            ),
            "child" => {
                send(&mut s, CHILD, ended()).unwrap();
                send(
                    &mut s,
                    ROOT,
                    json!({"sessionUpdate":"subagent_update","sessionId":CHILD,
                "state":{"state":"idle","stopReason":"cancelled","background":[]}}),
                )
            }
            "again" => {
                send(&mut s, ROOT, finish()).unwrap();
                send(&mut s, ROOT, tool())
            }
            "wrong-turn" => send(&mut s, ROOT, direct()),
            "new-child-turn" => send(&mut s, CHILD, user("next-child")),
            "new-root-turn" => send(&mut s, ROOT, user(MSG)),
            "no-mirror" => {
                send(&mut s, ROOT, exit()).unwrap();
                send(&mut s, ROOT, finish()).unwrap();
                send(&mut s, CHILD, ended()).unwrap();
                send(&mut s, ROOT, ended())
            }
            _ => unreachable!(),
        };
        assert!(result.is_err(), "{bad}");
        s.disconnect();
        assert!(s.drain().is_empty());
        assert!(s.lost_message().is_none());
    }
}

#[test]
fn r401_only_a_bounded_exact_set_can_transfer_and_cancel_uses_new_ordinals() {
    for n in [1, 32, 33] {
        let mut old = original(true);
        let mut list = Vec::new();
        let mut updates = Vec::new();
        for i in 0..n {
            let id = format!("terminal-{i}");
            let mut update = terminal();
            update["terminalId"] = json!(id);
            send(&mut old, ROOT, update.clone()).unwrap();
            list.push(json!({"type":"terminal","terminalId":id}));
            updates.push((ROOT, update));
        }
        let mut hold = ended();
        hold["background"] = json!(list);
        send(&mut old, ROOT, hold.clone()).unwrap();
        old.drain();
        if n > 32 {
            old.retain_running();
            old.disconnect();
            assert!(old.lost_message().is_none());
            continue;
        }
        let proof = disconnect(&mut old);
        let mut next = waiting(&proof);
        let mut history = vec![(ROOT, user(MSG)), (ROOT, marker())];
        updates.reverse();
        history.extend(updates);
        history.push((ROOT, hold));
        replay(&mut next, history).unwrap();
        next.drain();
        assert!(next.matches_replacement(Some(&proof)));
        let view = next.inspect("test".into(), 30).unwrap();
        assert_eq!(view["items"].as_array().unwrap().len(), n);
        let target = next
            .select(view["review"].as_str().unwrap(), 1, "test", 31)
            .unwrap();
        assert_eq!(target.params["terminalId"], format!("terminal-{}", n - 1));
    }
}

#[test]
fn r401_background_followup_still_requires_its_complete_predecessor_chain() {
    let proof = disconnect(&mut active());
    for prior in ["before", "another"] {
        let mut next = State::default();
        next.enable_background_resume();
        next.expect_ordered(MSG, &[super::mark("before")]).unwrap();
        next.expect_background(proof.clone()).unwrap();
        next.begin(
            9,
            "session/resume",
            &json!({"sessionId":ROOT,"replayFrom":{"type":"start"},"mcpServers":[]}),
            None,
        )
        .unwrap();
        let mut history = vec![(ROOT, user(prior)), (ROOT, user(MSG)), (ROOT, marker())];
        history.extend(frames(true));
        assert_eq!(replay(&mut next, history).is_ok(), prior == "before");
        next.drain();
        assert_eq!(next.matches_replacement(Some(&proof)), prior == "before");
    }
}

#[path = "acp_history_replay_tests.rs"]
mod mixed_tests;
