use super::*;
use crate::orchestration::model_gateway::owner_events::EventStream;

fn stream_document() -> Value {
    let mut doc = config();
    doc["protocol"] = json!("taomni.deepseek.chat.stream.v1");
    doc
}

fn frames() -> [Value; 3] {
    let mut first = reply();
    first["object"] = json!("chat.completion.chunk");
    let usage = first["usage"].take();
    first["choices"] = json!([{"index":0,"delta":{"role":"assistant","content":""},
        "finish_reason":null,"logprobs":null}]);
    let mut second = first.clone();
    second["choices"][0]["delta"] = json!({"content":"你好。"});
    let mut last = second.clone();
    last["choices"][0]["finish_reason"] = json!("stop");
    last["choices"][0]["delta"] = json!({});
    last["usage"] = usage;
    [first, second, last]
}

fn wire(parts: &[Value]) -> String {
    let mut body = ": keep-alive\r\n\r\n".to_string();
    for frame in parts {
        body.push_str(&format!("data: {frame}\r\n\r\n"));
    }
    body.push_str("data: [DONE]\n\n");
    body
}

fn decode(raw: &str) -> Result<Zeroizing<String>> {
    let m = parse(stream_document())?;
    let mut events = EventStream::new(&m, KEY)?;
    events.push(raw.as_bytes())?;
    Ok(events.finish()?.0)
}

#[test]
fn r1516_only_a_separate_signed_stream_may_send_the_canonical_sse_body() {
    let m = parse(stream_document()).unwrap();
    let original = parse(config()).unwrap();
    assert!(m.deepseek() && m.deepseek_stream() && m.owner_stream() && !m.gemini());
    assert_ne!(m.rotation_scope(), original.rotation_scope());
    assert!(EventStream::new(&original, KEY).is_err());
    assert!(EventStream::new(&m, "another").is_err());
    assert!(response(reply().to_string().as_bytes(), &m, KEY).is_err());
    let local = |value: Value| {
        contract::project(
            &m,
            &Method::POST,
            &LOCAL.parse().unwrap(),
            &headers(),
            value.to_string().as_bytes(),
        )
    };
    let mut extra = question();
    extra["stream"] = json!(true);
    assert!(local(extra).is_err());
    let mut request = local(question()).unwrap();
    assert!(request.stream);
    let http = relay::upstream(&reqwest::Client::new(), &m, &request, KEY).unwrap();
    assert_eq!(http.url().as_str(), ENDPOINT);
    assert_eq!(http.headers()["accept"], "text/event-stream");
    assert!(http.headers()["authorization"].is_sensitive());
    let body: Value = serde_json::from_slice(http.body().unwrap().as_bytes().unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"model":"deepseek-flash","max_tokens":1024,"stream":true,
        "stream_options":{"include_usage":true},"thinking":{"type":"disabled"},
        "messages":[{"role":"user","content":"Check my task-list"}]})
    );
    assert!(check(&original, &request, KEY).is_err());
    request.stream = false;
    assert!(check(&m, &request, KEY).is_err());
    request.stream = true;
    for replacement in [
        json!(null),
        json!({"include_usage":false}),
        json!({"include_usage":true,"extra":1}),
    ] {
        let mut invalid = body.clone();
        invalid["stream_options"] = replacement;
        request.body = invalid.to_string();
        assert!(check(&m, &request, KEY).is_err());
    }
}

#[test]
fn r1516_private_chunks_release_one_answer_only_after_metering_and_done() {
    let m = parse(stream_document()).unwrap();
    let body = wire(&frames());
    let mut events = EventStream::new(&m, KEY).unwrap();
    let mut checked = 0;
    let mut advances = 0;
    for (i, byte) in body.bytes().enumerate() {
        let next = events.push(&[byte]).unwrap();
        if next != checked {
            assert_eq!(next, i as u64 + 1);
            assert_eq!(byte, b'\n');
            checked = next;
            advances += 1;
        }
    }
    assert_eq!(advances, 4);
    assert_eq!(checked, body.len() as u64);
    assert_eq!(*events.finish().unwrap().0, "你好。");
    let mut combined = frames();
    combined[0]["choices"][0]["delta"]["content"] = json!("Hi ");
    combined[2]["choices"][0]["delta"]["content"] = json!("");
    assert_eq!(*decode(&wire(&combined)).unwrap(), "Hi 你好。");
}

#[test]
fn r1516_role_index_identity_and_model_must_remain_bound_across_the_stream() {
    for (field, replacement) in [
        ("object", json!("chat.completion")),
        ("model", json!("deepseek-v4-pro")),
        ("id", json!("replacement")),
        ("system_fingerprint", json!("other")),
        ("created", json!(5)),
        ("choices", json!([])),
        ("undeclared", json!(null)),
    ] {
        let mut invalid = frames();
        invalid[1][field] = replacement;
        assert!(decode(&wire(&invalid)).is_err(), "{field}");
    }
    for role in [json!("user"), json!(null), json!("tool")] {
        let mut invalid = frames();
        invalid[0]["choices"][0]["delta"]["role"] = role;
        assert!(decode(&wire(&invalid)).is_err());
    }
    let [start, delta, end] = frames();
    assert!(decode(&wire(&[delta.clone(), end.clone()])).is_err());
    assert!(decode(&wire(&[start.clone(), start, delta, end])).is_err());
    let mut invalid = frames();
    invalid[2]["choices"][0]["index"] = json!(1);
    assert!(decode(&wire(&invalid)).is_err());
}

#[test]
fn r1516_reject_tools_reasoning_unknown_keys_and_secrets_split_across_events() {
    for field in [
        "reasoning_content",
        "tool_calls",
        "function_call",
        "refusal",
        "audio",
    ] {
        let mut invalid = frames();
        invalid[1]["choices"][0]["delta"][field] = json!("private");
        assert!(decode(&wire(&invalid)).is_err());
    }
    for (a, b) in [
        ("sk", "-leak"),
        ("disposable-", "personal-example"),
        ("x", "\u{001f}"),
        (" ", " "),
    ] {
        let mut invalid = frames();
        invalid[0]["choices"][0]["delta"]["content"] = json!(a);
        invalid[1]["choices"][0]["delta"]["content"] = json!(b);
        assert!(decode(&wire(&invalid)).is_err());
    }
    let mut invalid = frames();
    invalid[1]["choices"][0]["delta"]["content"] = json!("x".repeat(32769));
    assert!(decode(&wire(&invalid)).is_err());
}

#[test]
fn r1516_stop_usage_is_mandatory_unique_and_consistent_with_the_signed_limit() {
    for (key, value) in [
        ("total_tokens", json!(19)),
        ("prompt_cache_miss_tokens", json!(8)),
        ("prompt_tokens_details", json!({"cached_tokens":5})),
        ("completion_tokens_details", json!({"reasoning_tokens":1})),
        ("completion_tokens_details", json!({"safety_tokens":8})),
    ] {
        let mut invalid = frames();
        invalid[2]["usage"][key] = value;
        assert!(decode(&wire(&invalid)).is_err());
    }
    let mut over = frames();
    over[2]["usage"]["completion_tokens"] = json!(1025);
    over[2]["usage"]["total_tokens"] = json!(1036);
    assert!(decode(&wire(&over)).is_err());
    for i in 0..3 {
        let mut missing = frames();
        missing[i].as_object_mut().unwrap().remove("usage");
        assert!(decode(&wire(&missing)).is_err());
        let mut missing = frames();
        missing[i]["choices"][0]
            .as_object_mut()
            .unwrap()
            .remove("finish_reason");
        assert!(decode(&wire(&missing)).is_err());
    }
    let mut early = frames();
    early[0]["usage"] = early[2]["usage"].clone();
    assert!(decode(&wire(&early)).is_err());
    for reason in [
        json!(null),
        json!("length"),
        json!("content_filter"),
        json!("tool_calls"),
    ] {
        let mut invalid = frames();
        invalid[2]["choices"][0]["finish_reason"] = reason;
        assert!(decode(&wire(&invalid)).is_err());
    }
    let mut invalid = frames();
    invalid[2]["choices"][0]["delta"]["content"] = json!("unexpected tail");
    assert!(decode(&wire(&invalid)).is_err());
}

#[test]
fn r1516_partial_trailing_duplicate_or_ill_formed_frames_never_finish() {
    let body = wire(&frames());
    for invalid in [
        body.replace("data: [DONE]\n\n", ""),
        body.trim_end().into(),
        format!("{body}data: [DONE]\n\n"),
        format!("{body}: keep-alive\n\n"),
        body.replacen("data:", "event: error\ndata:", 1),
        body.replacen("data:", "data: {}\ndata:", 1),
        body.replacen("\"usage\":", "\"usage\":null,\"usage\":", 1),
        body.replacen("\"index\":", "\"index\":0,\"index\":", 1),
        body.replacen("\r\n", "\rX", 1),
        wire(&frames()[..2]),
    ] {
        assert!(decode(&invalid).is_err());
    }
    let m = parse(stream_document()).unwrap();
    let mut broken = EventStream::new(&m, KEY).unwrap();
    assert!(broken.push(b"data: \xff\n\n").is_err());
    assert!(broken.push(body.as_bytes()).is_err());
    assert!(broken.finish().is_err());
}
