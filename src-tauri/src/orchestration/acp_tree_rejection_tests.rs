use super::*;

#[test]
fn r451_old_policies_incomplete_or_retired_subtrees_never_authorize_recovery() {
    for defect in [
        "direct-only",
        "mixed-history",
        "attempt",
        "no-cap",
        "wrong-cap",
        "no-leaf",
        "no-parent-state",
        "no-child-state",
        "ended",
        "unknown",
        "mirror-drift",
        "nested-drift",
        "alias",
        "same-id-other-type",
        "different-turn",
        "late-live-user",
        "bad-owner",
        "stopping",
    ] {
        let mut old = if defect == "mixed-history" {
            let mut state = State::default();
            state.enable_background_history();
            state
                .begin(3, "session/prompt", &json!({"sessionId":ROOT}), Some(ROOT))
                .unwrap();
            state.accept(&json!({"messageId":MSG})).unwrap();
            send(&mut state, ROOT, user(MSG)).unwrap();
            send(&mut state, ROOT, running(json!([]))).unwrap();
            state.drain();
            state
        } else {
            start(defect != "direct-only")
        };
        let mut data = frames(false);
        match defect {
            "no-cap" => data[8].1["capabilities"] = Value::Null,
            "wrong-cap" => data[4].1["capabilities"] = json!({"cancel":true}),
            "no-leaf" => {
                data.remove(7);
            }
            "no-parent-state" => {
                data.remove(5);
            }
            "no-child-state" => {
                data.remove(9);
            }
            "ended" => data.insert(9, (B, exit(INNER_TERM))),
            "unknown" => data[9].1["background"][0]["type"] = json!("future"),
            "mirror-drift" => data[4].1["state"]["background"][0]["terminalId"] = json!("foreign"),
            "nested-drift" => data[5].1["background"] = json!([]),
            "alias" => data[9].1["background"][0]["toolCallId"] = json!(INNER_TOOL),
            "same-id-other-type" => data[8].1["toolCallId"] = json!(OUTER_TERM),
            "different-turn" => data.insert(7, (B, user("other-message"))),
            "late-live-user" => data.insert(10, (B, user(B_MSG))),
            "bad-owner" => data[7].0 = A,
            "stopping" => data[9].1 = idle(inner()),
            _ => {}
        }
        let mut invalid = false;
        for (owner, frame) in data {
            if send(&mut old, owner, frame).is_err() {
                invalid = true;
                break;
            }
        }
        if invalid {
            continue;
        }
        old.drain();
        if defect == "attempt" {
            let view = review(&mut old);
            old.select(token(&view), 5, "owner", 51).unwrap();
        }
        old.retain_running();
        old.disconnect();
        assert!(old.lost_message().is_none(), "{defect}");
        assert!(old.lost_background().is_none(), "{defect}");
    }
}

#[test]
fn r451_each_ancestor_requires_its_own_accepted_turn_replay_and_fresh_capability() {
    let proof = disconnect(&mut original());
    for defect in [
        "root-user",
        "root-marker",
        "first-user",
        "first-marker",
        "child-user",
        "child-marker",
        "child-early",
        "branch-early",
        "live-user",
        "duplicate",
        "root-history",
        "child-history",
        "historical-ended",
        "no-live-update",
        "no-live-cap",
        "no-cap-mirror",
        "no-child-owner",
        "direct-mismatch",
        "no-child-state",
        "no-mirror",
        "same-count",
        "change-class",
        "cross-type",
        "extra-owner",
        "history-swap",
        "live-swap",
        "wrong-root",
        "foreign",
        "role-drift",
        "bad-marker",
        "closing",
        "list-flag",
        "wrong-active",
        "unknown",
    ] {
        let mut next = waiting(&proof);
        let mut data = frames(true);
        assert_eq!(data.len(), 21);
        match defect {
            "root-user" => data[0].1 = user("different"),
            "root-marker" => {
                data.remove(4);
            }
            "first-user" => data[8].1 = user("other"),
            "first-marker" => {
                data.remove(10);
            }
            "child-user" => data[13].1 = user(A_MSG),
            "child-marker" => {
                data.remove(16);
            }
            "child-early" => data.swap(13, 10),
            "branch-early" => data.swap(8, 4),
            "live-user" => data.insert(19, (B, user(B_MSG))),
            "duplicate" => data.insert(17, (B, marker())),
            "root-history" => {
                data.remove(3);
            }
            "child-history" => {
                data.remove(14);
            }
            "historical-ended" => data[14].1 = exit(INNER_TERM),
            "no-live-update" => {
                data.remove(17);
            }
            "no-live-cap" => data[17].1["capabilities"] = Value::Null,
            "no-cap-mirror" => data[11].1["capabilities"] = json!({}),
            "no-child-owner" => data[17].0 = A,
            "direct-mismatch" => data[12].1["background"] = json!([]),
            "no-child-state" => {
                data.remove(19);
            }
            "no-mirror" => {
                data[11].1.as_object_mut().unwrap().remove("state");
            }
            "same-count" => {
                data[14].1["terminalId"] = json!("replacement");
                data[17].1["terminalId"] = json!("replacement");
                data[19].1["background"][0]["terminalId"] = json!("replacement");
            }
            "change-class" => data[14].1 = tool(INNER_TERM),
            "cross-type" => data[17].1["toolCallId"] = json!(INNER_TOOL),
            "extra-owner" => data.insert(19, (A, terminal("new"))),
            "history-swap" => data[14].0 = A,
            "live-swap" => {
                data[17].0 = ROOT;
                data[5].0 = B;
            }
            "wrong-root" => data[20].1["background"][0]["terminalId"] = json!(INNER_TERM),
            "foreign" => data[14].0 = "other",
            "role-drift" => data[17].1["terminalId"] = json!(B),
            "bad-marker" => data[16].0 = ROOT,
            "closing" => data[19].1 = idle(inner()),
            "list-flag" => data[19].1["background"][1]["status"] = json!("cancelled"),
            "wrong-active" => data[18].1["status"] = json!("paused"),
            "unknown" => data[20].1["background"][0]["type"] = json!("future"),
            _ => unreachable!(),
        }
        assert!(replay(&mut next, data).is_err(), "{defect}");
        assert!(!next.attached());
        assert!(next.drain().is_empty());
        assert!(next.inspect("owner".into(), 50).is_err());
    }
}

#[test]
fn r451_no_parent_can_omit_replace_or_restart_unfinished_nested_work() {
    let proof = disconnect(&mut original());
    for defect in [
        "clear-root",
        "missing-parent",
        "drop-child",
        "replace-child",
        "mirror-omit",
        "direct-omit",
        "duplicate",
        "bad-tool-end",
        "bad-terminal-end",
        "signal",
        "reparent",
        "self",
        "nested",
        "cycle",
        "restart",
        "reason",
        "lost-branch",
        "borrowed-cap",
        "unseen-child",
        "unreported",
    ] {
        let mut next = restored(&proof);
        let result = match defect {
            "clear-root" => send(&mut next, ROOT, idle(json!([]))),
            "missing-parent" => send(
                &mut next,
                ROOT,
                idle(json!([terminal_ref(OUTER_TERM), tool_ref(OUTER_TOOL)])),
            ),
            "drop-child" => send(&mut next, A, idle(json!([]))),
            "replace-child" => send(&mut next, A, running(json!([child_ref("different")]))),
            "mirror-omit" => send(&mut next, A, child(B, idle(json!([])))),
            "direct-omit" => send(&mut next, B, idle(json!([]))),
            "duplicate" => send(
                &mut next,
                B,
                running(json!([terminal_ref(INNER_TERM), terminal_ref(INNER_TERM)])),
            ),
            "bad-tool-end" => send(
                &mut next,
                B,
                json!({"sessionUpdate":"tool_call_update","toolCallId":INNER_TOOL,"status":"unknown"}),
            ),
            "bad-terminal-end" => send(
                &mut next,
                B,
                json!({"sessionUpdate":"terminal_update","terminalId":INNER_TERM,"exitStatus":{}}),
            ),
            "signal" => send(
                &mut next,
                B,
                json!({"sessionUpdate":"terminal_update","terminalId":INNER_TERM,"exitStatus":{"signal":"kill","exitCode":9}}),
            ),
            "reparent" => send(&mut next, ROOT, child(B, running(inner()))),
            "self" => send(&mut next, B, child(B, running(inner()))),
            "nested" => send(&mut next, B, child("extra", running(json!([])))),
            "cycle" => send(&mut next, B, child(A, running(branch()))),
            "restart" => {
                send(&mut next, B, idle(inner())).unwrap();
                send(&mut next, B, running(inner()))
            }
            "reason" => {
                send(&mut next, B, idle(inner())).unwrap();
                let mut other = idle(inner());
                other["stopReason"] = json!("cancelled");
                send(&mut next, A, child(B, other))
            }
            "lost-branch" => {
                send(&mut next, B, exit(INNER_TERM)).unwrap();
                send(&mut next, B, done(INNER_TOOL)).unwrap();
                send(&mut next, B, idle(json!([]))).unwrap();
                send(&mut next, A, idle(json!([])))
            }
            "borrowed-cap" => send(&mut next, A, terminal(INNER_TERM)),
            "unseen-child" => send(&mut next, "not-in-tree", exit(INNER_TERM)),
            "unreported" => send(
                &mut next,
                B,
                json!({"sessionUpdate":"state_update","state":"running"}),
            ),
            _ => unreachable!(),
        };
        assert!(result.is_err(), "{defect}");
        next.disconnect();
        assert!(next.lost_background().is_none());
        assert!(next.drain().is_empty());
    }
}

#[test]
fn r451_scope_rejects_cross_policy_and_wrong_root_message_and_preserves_resident_order() {
    let proof = disconnect(&mut original());
    for option in ["direct", "historical", "wrong-turn"] {
        let mut state = State::default();
        match option {
            "direct" => state.enable_background_resume(),
            "historical" => state.enable_background_history(),
            _ => state.enable_background_tree(),
        }
        state
            .expect_ordered(if option == "wrong-turn" { "other" } else { MSG }, &[])
            .unwrap();
        assert!(state.expect_background(proof.clone()).is_err());
    }
    for previous in ["earlier", "different"] {
        let mut next = State::default();
        next.enable_background_tree();
        next.expect_ordered(MSG, &[super::super::mark("earlier")])
            .unwrap();
        next.expect_background(proof.clone()).unwrap();
        next.begin(
            7,
            "session/resume",
            &json!({"sessionId":ROOT,"replayFrom":{"type":"start"},"mcpServers":[]}),
            None,
        )
        .unwrap();
        let mut data = frames(true);
        data.insert(0, (ROOT, user(previous)));
        assert_eq!(replay(&mut next, data).is_ok(), previous == "earlier");
        next.drain();
        assert_eq!(
            next.matches_replacement(Some(&proof)),
            previous == "earlier"
        );
    }
}

#[path = "acp_tree_limit_tests.rs"]
mod limits;
