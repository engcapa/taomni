//! A verified, formerly nested tree whose only remaining work is direct.
use super::*;

fn direct() -> Value {
    json!([terminal_ref(OUTER_TERM), tool_ref(OUTER_TOOL)])
}

fn finish_branch() -> Frames {
    vec![
        (B, exit(INNER_TERM)),
        (B, done(INNER_TOOL)),
        (B, idle(json!([]))),
        (A, child(B, idle(json!([])))),
        (A, idle(json!([]))),
        (ROOT, child(A, idle(json!([])))),
        (ROOT, idle(direct())),
    ]
}

fn before_loss() -> State {
    let mut state = original_mixed(true);
    apply_frames(&mut state, finish_branch());
    assert!(matches!(state.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:Some(a)}] if a.subagents==0 && a.terminals==1 && a.tool_calls==1));
    state
}

fn records() -> Frames {
    vec![
        (ROOT, user(MSG)),
        (ROOT, terminal(CLOSED_ROOT)),
        (ROOT, exit(CLOSED_ROOT)),
        (ROOT, terminal(OUTER_TERM)),
        (ROOT, tool(OUTER_TOOL)),
        (ROOT, child(A, running(branch()))),
        (ROOT, child(A, idle(json!([])))),
        (ROOT, marker()),
        (ROOT, terminal(OUTER_TERM)),
        (ROOT, tool(OUTER_TOOL)),
        (A, user(A_MSG)),
        (A, child(B, running(full_inner()))),
        (A, child(B, idle(json!([])))),
        (A, marker()),
        (A, idle(json!([]))),
        (B, user(B_MSG)),
        (B, terminal(INNER_TERM)),
        (B, exit(INNER_TERM)),
        (B, tool(INNER_TOOL)),
        (B, done(INNER_TOOL)),
        (B, tool(CLOSED_TOOL)),
        (B, done(CLOSED_TOOL)),
        (B, child(CLOSED_CHILD, running(descendants()))),
        (B, child(CLOSED_CHILD, idle(json!([])))),
        (B, marker()),
        (B, idle(json!([]))),
        (CLOSED_CHILD, user(CLOSED_MSG)),
        (CLOSED_CHILD, terminal(CLOSED_TERM)),
        (CLOSED_CHILD, exit(CLOSED_TERM)),
        (CLOSED_CHILD, marker()),
        (CLOSED_CHILD, idle(json!([]))),
        (ROOT, idle(direct())),
    ]
}

fn resumed(proof: &Retained) -> State {
    let mut next = pending(proof);
    replay(&mut next, records()).unwrap();
    assert!(matches!(next.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:Some(a)}] if *a==proof.activity));
    assert!(next.matches_replacement(Some(proof)));
    assert!(next.recovered_history().is_none());
    assert_eq!(next.recovered_tree(), proof.tree_summary());
    next
}

#[test]
fn r1411_the_last_retired_child_still_requires_the_whole_original_tree() {
    let mut old = before_loss();
    let ticket = review(&mut old);
    let proof = retain(&mut old);
    assert_eq!(proof.prior_activity().len(), 2);
    let tree = proof.tree_summary().unwrap();
    assert!(tree.valid());
    assert_eq!((tree.version, tree.levels), (3, 0));
    assert_eq!(tree.root, tree.total);
    let closed = tree.closed.unwrap();
    assert_eq!(closed.original_levels, 3);
    assert_eq!(closed.root.subagents, 1);
    assert_eq!(closed.root.terminals, 1);
    assert_eq!(
        (
            closed.total.terminals,
            closed.total.tool_calls,
            closed.total.subagents
        ),
        (3, 2, 3)
    );
    let mut next = resumed(&proof);
    let now = review(&mut next);
    assert_eq!(now["tree"]["version"], 3);
    assert_eq!(now["tree"]["closed"], json!(closed));
    assert_eq!(now["tree"]["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(now["items"].as_array().unwrap().len(), 2);
    for id in [
        A,
        B,
        ROOT,
        INNER_TERM,
        INNER_TOOL,
        CLOSED_ROOT,
        CLOSED_CHILD,
        CLOSED_MSG,
    ] {
        assert!(!now.to_string().contains(id));
    }
    assert!(next.select(token(&ticket), 1, "owner", 51).is_err());
    assert!(next.select(token(&now), 3, "owner", 51).is_err());
    let fresh = review(&mut next);
    let selected = next.select(token(&fresh), 1, "owner", 51).unwrap();
    assert_eq!(
        selected.params,
        json!({"sessionId":ROOT,"terminalId":OUTER_TERM})
    );
    assert!(next.current(&selected, 52));
    send(&mut next, ROOT, exit(OUTER_TERM)).unwrap();
    assert!(!next.current(&selected, 53));
    send(&mut next, ROOT, idle(json!([tool_ref(OUTER_TOOL)]))).unwrap();
    assert!(matches!(next.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:Some(a)}] if a.tool_calls==1 && a.terminals==0));
    let reduced = review(&mut next);
    assert_eq!(reduced["items"][0]["ordinal"], 2);
    assert_eq!(reduced["tree"]["closed"], json!(closed));
    send(&mut next, ROOT, done(OUTER_TOOL)).unwrap();
    send(&mut next, ROOT, idle(json!([]))).unwrap();
    assert!(matches!(next.drain().as_slice(),
        [AdapterEvent::AcpBackground{activity:None},AdapterEvent::ForegroundEnded{stop_reason}] if stop_reason=="end_turn"));
    assert!(next.recovered_tree().is_none());
    assert!(next.select(token(&reduced), 2, "owner", 55).is_err());
}

fn refuse(proof: &Retained, frames: Frames, why: &str) {
    let mut next = pending(proof);
    assert!(replay(&mut next, frames).is_err(), "{why}");
    assert!(!next.matches_replacement(Some(proof)));
    assert!(next.recovered_tree().is_none());
    assert!(next.inspect("owner".into(), 50).is_err());
}

#[test]
fn r1411_replay_cannot_omit_an_archived_frame_or_the_new_direct_permissions() {
    let proof = retain(&mut before_loss());
    let all = records();
    for i in 0..all.len() {
        let mut fewer = all.clone();
        fewer.remove(i);
        refuse(&proof, fewer, &format!("missing frame {i}"));
    }
    for (owner, message) in [(A, A_MSG), (B, B_MSG), (CLOSED_CHILD, CLOSED_MSG)] {
        let mut changed = all.clone();
        let found = changed
            .iter_mut()
            .find(|(s, data)| *s == owner && *data == user(message))
            .unwrap();
        found.1 = user("other-message");
        refuse(&proof, changed, owner);
    }
}

#[test]
fn r1411_closed_tree_outcomes_and_owners_cannot_be_reassigned_after_disconnect() {
    let proof = retain(&mut before_loss());
    for index in [6, 12, 14, 17, 19, 23, 25, 28, 30] {
        let mut frames = records();
        match index {
            6 | 12 | 23 => frames[index].1["state"]["stopReason"] = json!("cancelled"),
            14 | 25 | 30 => frames[index].1["stopReason"] = json!("cancelled"),
            17 | 28 => frames[index].1["exitStatus"]["exitCode"] = json!(1),
            19 => frames[index].1["status"] = json!("failed"),
            _ => unreachable!(),
        }
        refuse(&proof, frames, &format!("changed frame {index}"));
    }
    let mut wrong = records();
    wrong[17].0 = A;
    refuse(&proof, wrong, "wrong terminal owner");
    let mut late = records();
    late.insert(9, (ROOT, child(A, running(branch()))));
    refuse(&proof, late, "returned child");
    let mut repeated = records();
    repeated.insert(18, (B, exit(INNER_TERM)));
    refuse(&proof, repeated, "repeated outcome");
}

#[test]
fn r1411_an_empty_live_descendant_list_cannot_downgrade_to_direct_history_or_revive_a_child() {
    let proof = retain(&mut before_loss());
    for nested in [true, false] {
        let mut next = State::default();
        if nested {
            next.enable_background_tree();
        } else {
            next.enable_background_history();
        }
        next.expect_ordered(MSG, &[]).unwrap();
        assert!(next.expect_background(proof.clone()).is_err());
    }
    for (owner, update) in [
        (ROOT, terminal(CLOSED_ROOT)),
        (ROOT, child(A, running(branch()))),
        (B, terminal(INNER_TERM)),
        (A, child(B, idle(json!([])))),
        (ROOT, tool(INNER_TOOL)),
    ] {
        let mut next = resumed(&proof);
        let current = review(&mut next);
        assert!(send(&mut next, owner, update).is_err());
        assert!(next.select(token(&current), 1, "owner", 51).is_err());
    }
}
