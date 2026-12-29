use super::*;

fn unavailable(mut old: State) {
    old.drain();
    old.retain_running();
    old.disconnect();
    assert!(old.lost_background().is_none());
}

fn reject(proof: &Retained, data: Frames, issue: &str) {
    let mut next = pending(proof);
    assert!(replay(&mut next, data).is_err(), "{issue}");
    assert!(!next.matches_replacement(Some(proof)));
    assert!(next.inspect("owner".into(), 50).is_err());
    assert!(next.recovered_tree().is_none());
}

fn locate(frames: &Frames, owner: &str, expected: Value) -> usize {
    frames
        .iter()
        .position(|(sid, frame)| *sid == owner && *frame == expected)
        .unwrap()
}

#[test]
fn r471_original_requires_a_complete_witnessed_tree_before_the_first_ending() {
    for problem in [
        "root",
        "direct",
        "parent",
        "unknown",
        "attempt",
        "capability",
        "early",
        "turn",
    ] {
        let mut before = opening(true);
        match problem {
            "root" => {
                before.pop();
            }
            "direct" => {
                before.retain(|(sid, frame)| {
                    *sid != CLOSED_CHILD || frame["sessionUpdate"] != "state_update"
                });
            }
            "parent" => {
                let frame = locate(&before, A, child(B, running(full_inner())));
                before[frame].1 = child(B, running(inner()));
            }
            "unknown" => {
                let frame = locate(&before, CLOSED_CHILD, terminal(CLOSED_TERM));
                before.remove(frame);
            }
            "capability" => {
                let frame = locate(&before, B, tool(CLOSED_TOOL));
                before[frame].1["capabilities"] = Value::Null;
            }
            "early" => {
                before.insert(11, (B, done(CLOSED_TOOL)));
            }
            "turn" => {
                let frame = locate(&before, CLOSED_CHILD, user(CLOSED_MSG));
                before.remove(frame);
            }
            "attempt" => {}
            _ => unreachable!(),
        }
        let mut old = started();
        apply_frames(&mut old, before);
        old.drain();
        if problem == "attempt" {
            let controls = review(&mut old);
            assert!(old.select(token(&controls), 1, "owner", 51).is_ok());
        }
        apply_frames(&mut old, ending(true));
        unavailable(old);
    }
}

#[test]
fn r471_original_closures_require_all_final_events_and_only_shrinking_lists() {
    for problem in [
        "tool",
        "terminal",
        "own",
        "mirror",
        "reason",
        "still-listed",
        "replace",
        "add",
        "reuse",
        "duplicate",
        "before-end",
    ] {
        let mut old = initial(true);
        let mut data = ending(true);
        match problem {
            "tool" => {
                data.remove(0);
            }
            "terminal" => {
                data.remove(1);
            }
            "own" => {
                data.remove(2);
            }
            "mirror" => {
                data.remove(3);
            }
            "reason" => data[3].1["state"]["stopReason"] = json!("cancelled"),
            "still-listed" => data[4].1 = running(full_inner()),
            "replace" => {
                data[5].1 = child(
                    B,
                    running(json!([terminal_ref(INNER_TERM), tool_ref("other")])),
                )
            }
            "add" => data.push((B, tool("late"))),
            "reuse" => data.push((B, terminal(CLOSED_TOOL))),
            "duplicate" => data.insert(3, (CLOSED_CHILD, idle(json!([])))),
            "before-end" => data.swap(1, 2),
            _ => unreachable!(),
        }
        apply_frames(&mut old, data);
        unavailable(old);
    }
}

#[test]
fn r471_mixed_replay_requires_both_full_history_and_fresh_live_snapshots() {
    let proof = retain(&mut original_mixed(true));
    let complete = replacement(true);
    // No message, announcement, completed status, barrier, current
    // capability, mirrored list or root summary can be omitted.
    for i in 0..complete.len() {
        let mut fewer = complete.clone();
        fewer.remove(i);
        reject(&proof, fewer, &format!("removed {i}"));
    }
}

#[test]
fn r471_neither_same_counts_nor_matching_ids_can_replace_the_original_outcome_or_owner() {
    let proof = retain(&mut original_mixed(true));
    let baseline = replacement(true);
    for (owner, frame, session, new) in [
        (
            ROOT,
            exit(CLOSED_ROOT),
            ROOT,
            json!({"sessionUpdate":"terminal_update","terminalId":CLOSED_ROOT,"exitStatus":{"signal":"SIGKILL"}}),
        ),
        (
            B,
            done(CLOSED_TOOL),
            B,
            json!({"sessionUpdate":"tool_call_update","toolCallId":CLOSED_TOOL,"status":"failed"}),
        ),
        (
            CLOSED_CHILD,
            exit(CLOSED_TERM),
            CLOSED_CHILD,
            json!({"sessionUpdate":"terminal_update","terminalId":CLOSED_TERM,"exitStatus":{"exitCode":1}}),
        ),
        (
            CLOSED_CHILD,
            exit(CLOSED_TERM),
            CLOSED_CHILD,
            json!({"sessionUpdate":"terminal_update","terminalId":CLOSED_TERM,"exitStatus":{"exitCode":0,"reason":"alternate"}}),
        ),
        (
            CLOSED_CHILD,
            terminal(CLOSED_TERM),
            B,
            terminal(CLOSED_TERM),
        ),
        (B, tool(CLOSED_TOOL), A, tool(CLOSED_TOOL)),
        (B, tool(CLOSED_TOOL), B, terminal(CLOSED_TOOL)),
        (CLOSED_CHILD, user(CLOSED_MSG), CLOSED_CHILD, user(B_MSG)),
        (B, user(B_MSG), B, user(CLOSED_MSG)),
        (
            A,
            child(B, running(full_inner())),
            A,
            child(B, running(inner())),
        ),
        (
            A,
            child(B, running(inner())),
            A,
            child(B, running(full_inner())),
        ),
        (
            B,
            child(CLOSED_CHILD, running(descendants())),
            B,
            child(CLOSED_CHILD, running(json!([]))),
        ),
        (
            B,
            child(CLOSED_CHILD, idle(json!([]))),
            B,
            child(CLOSED_CHILD, idle(descendants())),
        ),
        (
            CLOSED_CHILD,
            idle(json!([])),
            CLOSED_CHILD,
            running(json!([])),
        ),
        (
            CLOSED_CHILD,
            idle(json!([])),
            CLOSED_CHILD,
            idle(descendants()),
        ),
        (ROOT, idle(outer()), ROOT, idle(full_root())),
    ] {
        let mut data = baseline.clone();
        let index = locate(&data, owner, frame);
        data[index] = (session, new);
        reject(&proof, data, &format!("changed {index}"));
    }
}

#[test]
fn r471_historical_events_cannot_skip_ancestor_barriers_or_grant_current_cancellation() {
    let proof = retain(&mut original_mixed(true));
    for issue in [
        "duplicate",
        "message",
        "early",
        "child",
        "reason",
        "mixed-id",
        "history-only",
        "after-marker",
        "fresh",
    ] {
        let mut data = replacement(true);
        let root = locate(&data, ROOT, marker());
        let child_end = locate(&data, CLOSED_CHILD, idle(json!([])));
        let owner = locate(&data, B, marker());
        let branch_end = locate(&data, B, child(CLOSED_CHILD, idle(json!([]))));
        match issue {
            "duplicate" => data.insert(owner, (B, done(CLOSED_TOOL))),
            "message" => data.insert(root, (CLOSED_CHILD, user(CLOSED_MSG))),
            "early" => data.insert(owner, (CLOSED_CHILD, marker())),
            "child" => data.insert(branch_end, (B, child(CLOSED_CHILD, running(descendants())))),
            "reason" => data[child_end].1["stopReason"] = json!("cancelled"),
            "mixed-id" => data[branch_end].1["toolCallId"] = json!(CLOSED_TOOL),
            "history-only" => data[owner + 1].1["capabilities"] = Value::Null,
            "after-marker" => data.insert(owner + 1, (B, tool(CLOSED_TOOL))),
            "fresh" => data.insert(child_end + 1, (CLOSED_CHILD, terminal(CLOSED_TERM))),
            _ => unreachable!(),
        }
        reject(&proof, data, issue);
    }
}

#[test]
fn r471_recovered_controls_reject_revival_late_completion_and_changed_ancestry() {
    let proof = retain(&mut original_mixed(true));
    for (session, frame) in [
        (ROOT, terminal(CLOSED_ROOT)),
        (B, tool(CLOSED_TOOL)),
        (ROOT, tool(CLOSED_TERM)),
        (B, child(CLOSED_CHILD, running(json!([])))),
        (CLOSED_CHILD, user(CLOSED_MSG)),
        (CLOSED_CHILD, idle(json!([]))),
        (B, done(CLOSED_TOOL)),
        (A, terminal(INNER_TERM)),
        (ROOT, idle(full_root())),
        (A, child(B, running(full_inner()))),
    ] {
        let mut state = attach(&proof, true);
        let old = review(&mut state);
        let selection = state.select(token(&old), 5, "owner", 51).unwrap();
        assert!(send(&mut state, session, frame).is_err());
        assert!(!state.current(&selection, 52));
        assert!(state.inspect("owner".into(), 53).is_err());
    }
}
