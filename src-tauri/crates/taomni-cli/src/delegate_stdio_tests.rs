use super::*;

#[test]
fn r59_stdio_binds_parent_and_only_initialized_unique_calls_reach_core() {
    let initialize = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}});
    let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let mut call = json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"delegate_task","arguments":{"title":"inspect","idempotencyKey":"part-1"}}});
    let mut input = vec![ready.clone(), call.clone()];
    call["id"] = json!(0);
    input.extend([
        call.clone(),
        initialize,
        ready,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    ]);
    call["id"] = json!(3);
    input.extend([call.clone(), call.clone()]);
    call["id"] = json!(4);
    input.push(call.clone());
    for (i, key) in [
        "runId",
        "parentTaskId",
        "requestedScope",
        "spec",
        "agentId",
        "budgetScopeKey",
        "endpoint",
    ]
    .iter()
    .enumerate()
    {
        let mut invalid = call.clone();
        invalid["id"] = json!(100 + i);
        invalid["params"]["arguments"][key] = json!("other");
        input.push(invalid);
    }
    let frames = input
        .iter()
        .map(|req| format!("{req}\n"))
        .collect::<String>();
    let bound = Binding {
        run: "run".into(),
        parent: "parent".into(),
        dispatch: "dispatch".into(),
        agent: "Claude Code".into(),
    };
    let mut requests = vec![];
    let mut out = Vec::new();
    serve(frames.as_bytes(), &mut out, |args| {
        requests.push(bound.request(args));
        Some("task-a".into())
    })
    .unwrap();
    let rows: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), input.len() - 3);
    assert_eq!(rows[0]["error"]["code"], -32600);
    assert_eq!(rows[2]["result"]["tools"], json!([tool()]));
    assert_eq!(rows[3]["result"]["isError"], false);
    assert_eq!(rows[4]["error"]["code"], -32600);
    assert!(rows[6..].iter().all(|v| v["error"]["code"] == -32602));
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    let (_, p) = &requests[0];
    assert_eq!(p["action"], "delegate.task");
    assert_eq!(p["parentTaskId"], "parent");
    assert_eq!(p["requestedScope"], json!(["worktree:read"]));
    assert_eq!(p["strictBudget"], true);
}

#[test]
fn r59_stdio_refuses_truncated_and_overlong_frames() {
    for bad in [vec![b'a'; LIMIT as usize + 1], b"{}".to_vec()] {
        assert!(serve(bad.as_slice(), Vec::new(), |_| panic!()).is_err());
    }
    for key in ["", "a b", "a/b", "a\n"] {
        assert!(
            arguments(
                &json!({"name":"delegate_task","arguments":{"title":"x","idempotencyKey":key}})
            )
            .is_none()
        );
    }
}
