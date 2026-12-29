use super::*;

const PATH: [&str; 6] = [
    ROOT,
    A,
    B,
    "private-depth-three",
    "private-depth-four",
    "private-depth-five",
];

fn chain(levels: usize, leaves: usize, resume: bool) -> Frames {
    let names = (0..leaves).map(|n| format!("leaf-{n}")).collect::<Vec<_>>();
    let list = |depth: usize| {
        if depth < levels {
            json!([child_ref(PATH[depth + 1])])
        } else {
            json!(names.iter().map(|id| terminal_ref(id)).collect::<Vec<_>>())
        }
    };
    let mut data = Vec::new();
    for level in 0..=levels {
        let owner = PATH[level];
        if level != 0 {
            data.push((owner, user(&format!("message-{level}"))));
        } else if resume {
            data.push((ROOT, user(MSG)));
        }
        let announced = if level < levels {
            vec![(owner, child(PATH[level + 1], running(list(level + 1))))]
        } else {
            names
                .iter()
                .map(|id| (owner, terminal(id)))
                .collect::<Frames>()
        };
        if resume {
            data.extend(announced.clone());
            data.push((owner, marker()));
        }
        data.extend(announced);
        if level > 0 {
            data.push((owner, running(list(level))));
        }
    }
    data.push((ROOT, idle(list(0))));
    data
}

#[test]
fn r451_depth_and_total_bound_apply_to_every_session_together() {
    for (depth, leaves, allowed) in [
        (0, 1, true),
        (1, 1, true),
        (4, 28, true),
        (4, 29, false),
        (5, 1, false),
        (2, 31, false),
    ] {
        let mut original = start(true);
        for (sid, update) in chain(depth, leaves, false) {
            send(&mut original, sid, update).unwrap();
        }
        original.drain();
        if !allowed {
            original.retain_running();
            original.disconnect();
            assert!(original.lost_message().is_none());
            continue;
        }
        let proof = disconnect(&mut original);
        let summary = proof.tree_summary().unwrap();
        assert_eq!(summary.levels as usize, depth);
        assert_eq!(summary.total.terminals as usize, leaves);
        assert_eq!(summary.total.subagents as usize, depth);
        let mut restored = waiting(&proof);
        replay(&mut restored, chain(depth, leaves, true)).unwrap();
        restored.drain();
        assert!(restored.matches_replacement(Some(&proof)));
        let view = review(&mut restored);
        let last = depth + leaves;
        assert_eq!(view["tree"]["nodes"].as_array().unwrap().len(), last);
        let selection = restored.select(token(&view), last, "owner", 52).unwrap();
        assert_eq!(selection.params["sessionId"], PATH[depth]);
        assert_eq!(
            selection.params["terminalId"],
            format!("leaf-{}", leaves - 1)
        );
    }
}

#[test]
fn r451_mirrored_foreground_cancellation_cannot_discard_a_branch_or_clear_the_slot() {
    let proof = disconnect(&mut original());
    let mut next = restored(&proof);
    let mut stopped = idle(branch());
    stopped["stopReason"] = json!("cancelled");
    send(&mut next, ROOT, child(A, stopped.clone())).unwrap();
    assert!(next.inspect("owner".into(), 51).is_err());
    send(&mut next, A, stopped).unwrap();
    let view = review(&mut next);
    assert_eq!(view["tree"]["nodes"][2]["mode"], "waiting");
    assert_eq!(view["tree"]["nodes"][3]["parent"], 3);
    assert_eq!(view["tree"]["nodes"][5]["parent"], 4);
    assert!(next.select(token(&view), 3, "owner", 53).is_err());
    let action = next.select(token(&view), 6, "owner", 54).unwrap();
    assert_eq!(action.params["sessionId"], B);
    assert_eq!(action.params["toolCallId"], INNER_TOOL);
    assert!(next.drain().is_empty());
    assert!(send(&mut next, ROOT, idle(json!([]))).is_err());
}

#[test]
fn r451_no_replacement_confirmation_when_a_descendant_or_owner_changes_during_install() {
    let proof = disconnect(&mut original());
    for (owner, frame) in [
        (B, exit(INNER_TERM)),
        (
            B,
            json!({"sessionUpdate":"tool_call_update","toolCallId":INNER_TOOL,"capabilities":null}),
        ),
        (A, child(B, idle(inner()))),
        (ROOT, child(A, idle(branch()))),
    ] {
        let mut next = restored(&proof);
        send(&mut next, owner, frame).unwrap();
        assert!(!next.matches_replacement(Some(&proof)));
        assert!(next.drain().is_empty());
    }
}
