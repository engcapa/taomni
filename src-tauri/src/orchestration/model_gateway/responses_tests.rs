use super::*;
const GPT: &str = "gpt-example";
pub(super) fn config() -> Value {
    let mut doc = document();
    doc["protocol"] = json!("taomni.responses.v1");
    doc["model"] = json!(GPT);
    doc
}
fn responses_manifest() -> Manifest {
    Manifest::parse("codex", config().to_string().as_bytes()).unwrap()
}
pub(super) fn packet() -> Value {
    json!({"model":GPT,"stream":true,"store":false,"input":[
        {"type":"message","role":"developer","content":[{"type":"input_text","text":"text only"}]},
        {"type":"reasoning","id":"local-only","encrypted_content":"local-only"},
        {"role":"user","content":[{"type":"input_text","text":"approved text"}]}],
        "client_metadata":{"device":"local-only"},"include":["reasoning.encrypted_content"],
        "tools":[{"type":"function","name":"local-only"}],"tool_choice":"auto","parallel_tool_calls":true,
        "prompt_cache_key":"local-only","reasoning":{"effort":"medium"}})
}
fn project_responses(body: &Value, path: &str) -> Result<contract::Projection> {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer local-only"),
    );
    contract::project(
        &responses_manifest(),
        &Method::POST,
        &path.parse().unwrap(),
        &headers,
        body.to_string().as_bytes(),
    )
}
pub(super) fn projected() -> contract::Projection {
    project_responses(&packet(), "/v1/responses").unwrap()
}

#[test]
fn r110_codex_transport_uses_a_signed_text_only_non_storing_request() {
    assert!(Manifest::parse("claude-code", config().to_string().as_bytes()).is_err());
    let mut invalid = config();
    invalid["model"] = json!(MODEL);
    assert!(Manifest::parse("codex", invalid.to_string().as_bytes()).is_err());
    let projection = projected();
    assert!(projection.stream && projection.beta.is_none());
    assert!(!projection.body.contains("local-only"));
    let payload: Value = serde_json::from_str(&projection.body).unwrap();
    assert_eq!(payload["max_output_tokens"], 256);
    assert_eq!(payload["store"], false);
    assert_eq!(payload["tools"], json!([]));
    assert_eq!(payload["tool_choice"], "none");
    assert_eq!(payload["parallel_tool_calls"], false);
    assert_eq!(payload["input"][1]["content"][0]["text"], "approved text");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let req = relay::upstream(&client, &responses_manifest(), &projection, KEY).unwrap();
    assert_eq!(req.url().as_str(), "https://api.openai.com/v1/responses");
    assert_eq!(
        req.body().unwrap().as_bytes().unwrap(),
        projection.body.as_bytes()
    );
    assert!(req.headers()["authorization"].is_sensitive());
    assert_eq!(req.headers()["authorization"], format!("Bearer {KEY}"));
    assert!(!req.headers().contains_key("x-api-key"));
    assert!(relay::upstream(&client, &responses_manifest(), &projection, "wrong").is_err());
    let other = relay::upstream(&client, &manifest(), &prompt(), KEY).unwrap();
    assert!(other.headers()["x-api-key"].is_sensitive());
    assert!(!other.headers().contains_key("authorization"));
    assert_eq!(
        other.url().as_str(),
        "https://api.anthropic.com/v1/messages"
    );
}

#[test]
fn r110_rejects_history_references_hosted_tools_alternate_models_and_destinations() {
    for path in [
        "/v1/responses?beta=true",
        "/v1/messages",
        "/v1/responses/compact",
        "https://example.invalid/v1/responses",
    ] {
        assert!(project_responses(&packet(), path).is_err());
    }
    for (field, value) in [
        ("model", json!("other")),
        ("store", json!(true)),
        ("stream", json!(false)),
        ("access_programs", json!({})),
        ("previous_response_id", json!("external")),
        ("conversation", json!("id")),
        ("service_tier", json!("priority")),
        ("instructions", json!("sk-proj-example")),
        ("max_output_tokens", json!(257)),
        ("max_output_tokens", json!(0)),
        ("tools", json!([{"type":"web_search"}])),
        ("tools", json!([{"type":"mcp"}])),
        ("tool_choice", json!("required")),
        ("input", json!([{"type":"item_reference","id":"opaque"}])),
        (
            "input",
            json!([{"role":"user","content":[{"type":"input_image","image_url":"https://example.invalid"}]}]),
        ),
        (
            "input",
            json!([{"type":"reasoning","encrypted_content":"opaque"}]),
        ),
    ] {
        let mut body = packet();
        body[field] = value;
        assert!(
            project_responses(&body, "/v1/responses").is_err(),
            "{field}"
        );
    }
}

pub(super) fn events() -> Vec<Value> {
    let first = json!({"object":"response","status":"in_progress","id":"resp_A","model":GPT,"output":[],"store":false,"tools":[]});
    let mut last = first.clone();
    last["status"] = json!("completed");
    last["output"] = json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"reviewed"}]}]);
    vec![
        json!({"type":"response.created","response":first,"sequence_number":0}),
        json!({"type":"response.output_text.delta","delta":"reviewed","sequence_number":1}),
        json!({"type":"response.completed","response":last,"sequence_number":2}),
    ]
}

fn frames(items: &[Value]) -> String {
    items
        .iter()
        .map(|v| {
            format!(
                "event: {}\r\ndata: {v}\r\n\r\n",
                v["type"].as_str().unwrap()
            )
        })
        .collect()
}

#[test]
fn r110_stream_requires_ordered_text_completion_from_the_same_response() {
    let events = events();
    let body = frames(&events);
    let verify = |s: &str| responses::verify(s.as_bytes(), GPT, KEY);
    assert!(verify(&body).is_ok());
    for bad in [
        frames(&events[..2]),
        frames(&events[1..]),
        format!("{body}{body}"),
        body.trim().to_owned(),
        body.replace("event: response.created", "event: response.failed"),
        body.replace("reviewed", KEY),
        body.replace("reviewed", &format!("{}{}", r#"\u0064"#, &KEY[1..])),
        body.replace(
            "response.output_text.delta",
            "response.function_call_arguments.delta",
        ),
        body.replace("response.completed", "response.incomplete"),
        body.replace(GPT, "gpt-other"),
    ] {
        assert!(verify(&bad).is_err());
    }
    for (path, value) in [
        ("/sequence_number", json!(5)),
        ("/response/model", json!("crossed")),
        ("/response/id", json!("resp_B")),
        ("/response/store", json!(true)),
        ("/response/status", json!("incomplete")),
        ("/response/output/0/type", json!("function_call")),
        ("/response/tools", json!([{"type":"mcp"}])),
    ] {
        let mut bad = events.clone();
        *bad[2].pointer_mut(path).unwrap() = value;
        assert!(verify(&frames(&bad)).is_err(), "{path}");
    }
}

#[tokio::test]
async fn r110_signed_codex_strict_charge_grant_and_review_cannot_switch_agents() {
    let mut doc = config();
    doc["allInRequestNanoUsd"] = json!("10");
    let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, doc).await;
    let (reg, answer) = review::request(f.state.clone(), projected()).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    assert_eq!(view["endpoint"], "https://api.openai.com/v1/responses");
    assert_eq!(view["provider"], "codex");
    assert_eq!(view["ceiling"]["totalNanoUsd"], "20");
    assert!(!view.to_string().contains("local-only"));
    f.call("main", f.approve(&view)).unwrap();
    let permit = answer.await.unwrap();
    let mut receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    receipt.finalize("confirmed").unwrap();
    drop(reg);
    let (reg, _rx) = review::request(f.state.clone(), projected()).unwrap();
    let pending = f.call("main", Value::Null).unwrap();
    {
        let s = f.owner.store_guard().unwrap();
        let dest: String = s
            .conn
            .query_row(
                "SELECT destinations_json FROM grants WHERE dispatch_id=?1",
                [&f.state.dispatch],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dest, r#"["local:workspace","model:openai"]"#);
        s.conn
            .execute(
                "UPDATE tasks SET agent_id='Claude Code' WHERE id=?1",
                [&f.state.task],
            )
            .unwrap();
        assert!(!s.approved_model_plan(&f.state.task).unwrap());
    }
    assert!(f.call("main", f.approve(&pending)).is_err());
    drop(reg);
}

#[tokio::test]
async fn r110_only_the_original_provider_can_reuse_a_legacy_plan_receipt() {
    let f = fixture().await;
    let s = f.owner.store_guard().unwrap();
    s.conn.execute("UPDATE settings SET value_json=json_remove(value_json,'$.agent') WHERE key='model.plan.v1.'||?1",[&f.state.task]).unwrap();
    assert!(s.approved_model_plan(&f.state.task).unwrap());
    s.conn
        .execute(
            "UPDATE tasks SET agent_id='Codex' WHERE id=?1",
            [&f.state.task],
        )
        .unwrap();
    assert!(!s.approved_model_plan(&f.state.task).unwrap());
}
