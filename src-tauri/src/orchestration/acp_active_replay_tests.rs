use super::super::*;

fn user(id: &str) -> Value {
    json!({"sessionUpdate":"user_message","messageId":id})
}
fn active() -> Value {
    json!({"sessionUpdate":"state_update","state":"running","background":[]})
}
fn marker() -> Value {
    json!({"sessionUpdate":"replay_complete"})
}
fn notify(s: &mut State, update: Value, live: bool) -> Result<(), OrchestrationError> {
    s.observe(
        &json!({"sessionId":"root","update":update}),
        live.then_some("root"),
    )
}
fn waiting() -> State {
    let mut s = State::default();
    s.expect_message("accepted").unwrap();
    s.begin(
        10,
        "session/resume",
        &json!({"sessionId":"root","replayFrom":{"type":"start"},"mcpServers":[]}),
        None,
    )
    .unwrap();
    s
}

#[test]
fn r259_replay_binds_one_retained_message_and_only_the_new_live_end_can_finish_it() {
    let mut s = waiting();
    for u in [
        user("prior"),
        user("accepted"),
        json!({"sessionUpdate":"user_message_chunk","messageId":"accepted","text":"note"}),
        marker(),
        active(),
    ] {
        notify(&mut s, u, false).unwrap();
        assert!(s.drain().is_empty());
        assert!(!s.can_request());
    }
    assert_eq!(
        s.complete_open(10, &json!({})).unwrap().as_deref(),
        Some("root")
    );
    assert!(s.attached());
    assert!(matches!(
        s.drain().as_slice(),
        [AdapterEvent::ForegroundRunning]
    ));
    assert!(s.drain().is_empty());
    assert!(
        s.begin(
            11,
            "session/prompt",
            &json!({"sessionId":"root"}),
            Some("root")
        )
        .is_err()
    );
    notify(&mut s,json!({"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}),true).unwrap();
    assert!(
        matches!(s.drain().as_slice(),[AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn")
    );
    assert!(s.drain().is_empty());
    s.retain_running();
    s.disconnect();
    assert!(s.lost_message().is_none());
}

#[test]
fn r259_replay_rejects_foreign_newer_missing_or_unconfirmed_messages_and_ambiguous_state() {
    for updates in [
        vec![],
        vec![user("other")],
        vec![user("other"), marker(), active()],
        vec![user("accepted"), user("other"), marker(), active()],
        vec![user("accepted"), marker(), user("accepted"), active()],
        vec![user("accepted"), marker()],
        vec![user("accepted"), active(), marker()],
        vec![user("accepted"), marker(), marker(), active()],
        vec![user("accepted"), marker(), active(), active()],
        vec![
            user("accepted"),
            marker(),
            json!({"sessionUpdate":"state_update","state":"running"}),
        ],
        vec![
            user("accepted"),
            marker(),
            json!({"sessionUpdate":"state_update","state":"requires_action","background":[]}),
        ],
        vec![
            user("accepted"),
            marker(),
            json!({"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}),
        ],
        vec![
            user("accepted"),
            marker(),
            json!({"sessionUpdate":"state_update","state":"running","background":[{"type":"future"}]}),
        ],
    ] {
        let mut s = waiting();
        if updates
            .into_iter()
            .all(|u| notify(&mut s, u, false).is_ok())
        {
            assert!(s.complete_open(10, &json!({})).is_err());
        }
        assert!(!s.attached());
        assert!(s.drain().is_empty());
    }
    let mut s = waiting();
    s.observe(
        &json!({"sessionId":"other","update":user("accepted")}),
        None,
    )
    .unwrap();
    assert!(notify(&mut s, marker(), false).is_err());
    let mut s = waiting();
    for u in [user("accepted"), marker(), active()] {
        notify(&mut s, u, false).unwrap();
    }
    assert!(s.complete_open(10, &json!({"sessionId":"other"})).is_err());
    assert!(!s.attached());
    for (method, params) in [
        ("session/new", json!({})),
        ("session/prompt", json!({"sessionId":"root"})),
        ("session/resume", json!({"sessionId":"root"})),
        (
            "session/resume",
            json!({"sessionId":"root","replayFrom":{"type":"start"},"mcpServers":[{}]}),
        ),
    ] {
        let mut s = State::default();
        s.expect_message("accepted").unwrap();
        assert!(s.begin(9, method, &params, None).is_err());
    }
}

#[test]
fn r259_only_an_inserted_echoed_running_root_without_interrupt_can_transfer_once() {
    for condition in [
        "lost-ack",
        "missing-echo",
        "not-running",
        "interrupted",
        "busy",
        "exact",
    ] {
        let mut s = State::default();
        s.begin(
            3,
            "session/prompt",
            &json!({"sessionId":"root"}),
            Some("root"),
        )
        .unwrap();
        if condition != "lost-ack" {
            s.accept(&json!({"messageId":"accepted"})).unwrap();
        }
        if condition != "missing-echo" {
            notify(&mut s, user("accepted"), true).unwrap();
        }
        if condition != "not-running" {
            notify(&mut s, active(), true).unwrap();
        }
        s.drain();
        if condition == "busy" {
            let mut change = active();
            change["background"] = json!([{"type":"future"}]);
            notify(&mut s, change, true).unwrap();
        }
        if condition == "interrupted" {
            let review = s.inspect_interrupt("active".into(), 200).unwrap();
            s.interrupt(review["review"].as_str().unwrap(), "active", 201)
                .unwrap();
        }
        s.retain_running();
        assert!(s.lost_message().is_none());
        s.disconnect();
        assert_eq!(
            s.lost_message().as_deref(),
            (condition == "exact").then_some("accepted")
        );
    }
    let mut s = waiting();
    for u in [user("accepted"), marker(), active()] {
        notify(&mut s, u, false).unwrap();
    }
    s.complete_open(10, &json!({})).unwrap();
    s.drain();
    s.retain_running();
    s.disconnect();
    assert!(s.lost_message().is_none());
}

fn live(state: &mut State, prompt: u64, id: &str, done: bool) {
    state
        .begin(
            prompt,
            "session/prompt",
            &json!({"sessionId":"root"}),
            Some("root"),
        )
        .unwrap();
    notify(state, user(id), true).unwrap();
    notify(state, active(), true).unwrap();
    state.accept(&json!({"messageId":id})).unwrap();
    assert!(matches!(
        state.drain().as_slice(),
        [AdapterEvent::ForegroundRunning]
    ));
    if done {
        notify(state,json!({"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}),true).unwrap();
        assert!(matches!(
            state.drain().as_slice(),
            [AdapterEvent::ForegroundEnded { .. }]
        ));
    }
}

#[test]
fn r316_each_resident_answer_requires_all_previous_message_identities_in_order() {
    let mut original = State::default();
    live(&mut original, 3, "one", true);
    live(&mut original, 4, "two", true);
    live(&mut original, 5, "three", false);
    original.retain_running();
    original.disconnect();
    let prior = original.prior_messages(3, "three").unwrap();
    assert_eq!(prior.len(), 2);
    assert!(original.prior_messages(2, "three").is_err());
    assert!(original.prior_messages(4, "three").is_err());
    assert!(original.prior_messages(3, "different").is_err());
    for (ids, ok) in [
        (vec!["one", "two", "three"], true),
        (vec!["two", "one", "three"], false),
        (vec!["one", "three"], false),
        (vec!["one", "one", "two", "three"], false),
        (vec!["one", "two", "three", "three"], false),
        (vec!["three"], false),
        (vec!["extra", "one", "two", "three"], false),
        (vec!["one", "two", "three", "next"], false),
    ] {
        let mut state = State::default();
        state.expect_ordered("three", &prior).unwrap();
        state
            .begin(
                10,
                "session/resume",
                &json!({"sessionId":"root","replayFrom":{"type":"start"},"mcpServers":[]}),
                None,
            )
            .unwrap();
        let accepted = ids.iter().all(|id| {
            notify(&mut state, user(id), false).is_ok()
                && notify(
                    &mut state,
                    json!({"sessionUpdate":"user_message_chunk","messageId":id}),
                    false,
                )
                .is_ok()
        }) && notify(&mut state, marker(), false).is_ok()
            && notify(&mut state, active(), false).is_ok()
            && state.complete_open(10, &json!({})).is_ok();
        assert_eq!(accepted, ok, "{ids:?}");
        assert_eq!(state.attached(), ok);
        if ok {
            assert!(matches!(
                state.drain().as_slice(),
                [AdapterEvent::ForegroundRunning]
            ));
            state.retain_running();
            state.disconnect();
            assert!(state.lost_message().is_none());
        }
    }
}

#[test]
fn r316_duplicate_reused_or_overlong_resident_history_is_never_truncated_into_an_approval() {
    for ids in [vec!["old", "old", "last"], vec!["old", "next", "old"]] {
        let mut state = State::default();
        live(&mut state, 3, ids[0], true);
        live(&mut state, 4, ids[1], true);
        live(&mut state, 5, ids[2], false);
        state.retain_running();
        state.disconnect();
        assert!(state.prior_messages(3, ids[2]).is_err());
    }
    for turns in [127usize, 128] {
        let mut state = State::default();
        for i in 0..turns {
            live(&mut state, i as u64 + 3, &format!("old-{i}"), true);
        }
        live(&mut state, 140, "last", false);
        state.retain_running();
        state.disconnect();
        assert_eq!(
            state.prior_messages(turns as i64 + 1, "last").is_ok(),
            turns == 127
        );
    }
}
