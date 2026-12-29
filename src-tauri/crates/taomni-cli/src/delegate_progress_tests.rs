use super::*;

fn task() -> String {
    format!("task-{}", "7".repeat(32))
}

fn args() -> Value {
    json!({"name":"delegate_status","arguments":{"taskId":task(),"idempotencyKey":"first-child"}})
}
fn response() -> Value {
    json!({"taskId":task(),"state":"queued","attempt":0,"outcome":"pending"})
}

fn transcript(version: &str, enabled: bool) -> Vec<Value> {
    let frames = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":version}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":args()}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":args()}),
    ];
    let text: String = frames.iter().map(|v| format!("{v}\n")).collect();
    let mut count = 0;
    let mut read = |v: StatusArguments| {
        count += 1;
        assert_eq!(v.task_id, task());
        assert_eq!(v.idempotency_key, "first-child");
        Some(response())
    };
    let mut bytes = Vec::new();
    let cb = if enabled {
        Some(&mut read as &mut Read<'_>)
    } else {
        None
    };
    serve_with_status(
        text.as_bytes(),
        &mut bytes,
        |_| panic!("read created a task"),
        cb,
    )
    .unwrap();
    assert_eq!(count, usize::from(enabled));
    String::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn r581_status_requires_explicit_negotiation_and_never_replays_a_duplicate_rpc() {
    for version in VERSIONS {
        let disabled = transcript(version, false);
        assert_eq!(
            disabled[1]["result"]["tools"],
            json!([super::super::tool()])
        );
        assert_eq!(disabled[2]["error"]["code"], -32602);
        let rows = transcript(version, true);
        let modern = matches!(*version, "2025-11-25" | "2025-06-18");
        let tools = &rows[1]["result"]["tools"];
        assert_eq!(tools.as_array().unwrap().len(), 2);
        assert_eq!(tools[1]["name"], "delegate_status");
        assert_eq!(tools[1].get("outputSchema").is_some(), modern);
        let result = &rows[2]["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result.get("structuredContent").is_some(), modern);
        if modern {
            assert_eq!(result["structuredContent"], response());
        }
        assert_eq!(result["content"][0]["text"], response().to_string());
        assert_eq!(rows[3]["error"]["code"], -32600);
    }
}

#[test]
fn r581_lookups_bind_the_exact_creation_key_and_use_distinct_fresh_read_ids() {
    let mut bound = Binding {
        run: "r".into(),
        parent: "p".into(),
        dispatch: "d".into(),
        agent: "Codex".into(),
    };
    let create = bound
        .request(Arguments {
            title: "inspect".into(),
            idempotency_key: "first-child".into(),
        })
        .0;
    let make = |b: &Binding| parse(&args()).unwrap().request(b);
    let (id, data) = make(&bound);
    assert_eq!(
        data,
        json!({"action":"delegate.status","taskId":task(),"runId":"r","parentTaskId":"p","creationId":create})
    );
    assert!(!data.to_string().contains("first-child"));
    assert_eq!(id.len(), 64);
    assert_ne!(id, create);
    assert_ne!(id, make(&bound).0);
    bound.dispatch = "another".into();
    assert_ne!(make(&bound).1["creationId"], create);
}

#[test]
fn r581_unknown_status_targets_and_authority_parameters_are_rejected_before_core() {
    for patch in [
        json!({"taskId":"*"}),
        json!({"taskId":"task-123"}),
        json!({"taskId":format!("task-{}","A".repeat(32))}),
        json!({"taskId":7}),
        json!({"idempotencyKey":"a/b"}),
        json!({"idempotencyKey":"x".repeat(65)}),
        json!({"runId":"forged"}),
        json!({"agentId":"Codex"}),
        json!({"creationId":"private"}),
        json!({"title":"create something"}),
        json!({"includeOutput":true}),
        json!({"limit":1}),
    ] {
        let mut raw = args();
        raw["arguments"]
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert_eq!(
            call(&raw, true, Some(&mut |_| panic!("invalid request passed"))),
            Err(-32602)
        );
    }
    let mut raw = args();
    raw["actor"] = json!("human");
    assert!(parse(&raw).is_none());
}

#[test]
fn r581_only_fixed_owned_outcomes_can_cross_the_mcp_boundary() {
    for (state, attempt, outcome) in [
        ("queued", 0, "pending"),
        ("starting", 1, "pending"),
        ("running", 1, "pending"),
        ("waiting", 1, "pending"),
        ("stopping", 1, "pending"),
        ("fenced", 1, "unknown"),
        ("finished", 1, "succeeded"),
        ("finished", 1, "failed"),
        ("finished", 0, "cancelled"),
    ] {
        let row = json!({"taskId":task(),"state":state,"attempt":attempt,"outcome":outcome});
        assert!(valid(&task(), &row));
    }
    for patch in [
        json!({"taskId":"other"}),
        json!({"title":"private"}),
        json!({"state":"private"}),
        json!({"state":"finished","outcome":"succeeded"}),
        json!({"attempt":-1}),
        json!({"attempt":"0"}),
        json!({"attempt":4_294_967_296_u64}),
        json!({"outcome":"succeeded"}),
        json!({"toolOutput":"private"}),
        json!({"state":"fenced","outcome":"failed"}),
    ] {
        let mut row = response();
        row.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let result = call(&args(), true, Some(&mut |_| Some(row.clone()))).unwrap();
        assert_eq!(result["isError"], true);
        assert!(result.get("structuredContent").is_none());
        assert!(!result.to_string().contains("private"));
    }
}
