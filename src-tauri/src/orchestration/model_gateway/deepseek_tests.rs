use super::*;
use crate::orchestration::model_gateway::{contract, relay};
use axum::http::{HeaderMap, HeaderValue, Method, Uri};

const KEY: &str = "disposable-personal-example";
const SESSION: &str = "16a8210e-81d9-4fa8-8deb-a628704ed73a";

fn config() -> Value {
    json!({"protocol":"taomni.deepseek.chat.v1","model":"deepseek-flash",
        "maxRequests":1,"maxOutputTokens":1024,"cliSha256":"b".repeat(64),
        "workerSha256":"b".repeat(64),"keySha256":contract::digest(KEY.as_bytes()),
        "allInRequestNanoUsd":"20"})
}

fn parse(document: Value) -> Result<Manifest> {
    Manifest::parse("deepseek", document.to_string().as_bytes())
}

fn question() -> Value {
    json!({"model":"deepseek-flash","maxOutputTokens":1024,"sessionId":SESSION,"text":"Check my task-list"})
}

fn headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers.insert("host", HeaderValue::from_static("localhost"));
    headers
}

fn project(doc: Value, path: &str, headers: &HeaderMap) -> Result<Projection> {
    contract::project(
        &parse(config())?,
        &Method::POST,
        &path.parse::<Uri>().unwrap(),
        headers,
        doc.to_string().as_bytes(),
    )
}

fn reply() -> Value {
    json!({"id":"synthetic-id","model":"deepseek-flash","object":"chat.completion","created":4,
        "system_fingerprint":"verified-sample",
        "choices":[{"message":{"role":"assistant","content":"A plain response."},
            "index":0,"finish_reason":"stop","logprobs":null}],
        "usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18,
            "prompt_cache_hit_tokens":4,"prompt_cache_miss_tokens":7,
            "prompt_tokens_details":{"cached_tokens":4},
            "completion_tokens_details":{"reasoning_tokens":0,"safety_tokens":1}}})
}

fn checked(value: Value) -> Result<(Zeroizing<String>, Reading)> {
    response(value.to_string().as_bytes(), &parse(config())?, KEY)
}

#[test]
fn r1376_the_signed_endpoint_never_uses_a_legacy_alias_or_inferred_model() {
    for model in ["deepseek-flash", "deepseek-v4-pro"] {
        let mut doc = config();
        doc["model"] = json!(model);
        let manifest = parse(doc.clone()).unwrap();
        assert_eq!(manifest.provider(), "deepseek");
        assert_eq!(
            manifest.endpoint(),
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(manifest.destination(), "model:deepseek");
        assert_eq!(manifest.agent(), "DeepSeek API");
        assert!(!manifest.gemini() && !manifest.dialog() && !manifest.responses());
        for other in [
            "claude-code",
            "codex",
            "google-gemini",
            "deepseek-coder",
            "acp",
        ] {
            assert!(Manifest::parse(other, doc.to_string().as_bytes()).is_err());
        }
    }
    for (name, value) in [
        ("protocol", json!("taomni.gemini.generate.v1")),
        ("endpoint", json!("https://invalid.example")),
        ("workerSha256", json!("a".repeat(64))),
        ("maxRequests", json!(2)),
        ("maxOutputTokens", json!(8193)),
        ("model", json!("deepseek-chat")),
        ("model", json!("deepseek-flash/path")),
        ("allInRequestNanoUsd", Value::Null),
        ("allInRequestNanoUsd", json!("01")),
        ("allInRequestNanoUsd", json!("0")),
    ] {
        let mut doc = config();
        doc[name] = value;
        assert!(parse(doc).is_err(), "{name}");
    }
}

#[test]
fn r1376_non_streaming_post_has_only_the_approved_question_and_private_bearer() {
    let manifest = parse(config()).unwrap();
    let request = project(question(), LOCAL, &headers()).unwrap();
    let http = relay::upstream(&reqwest::Client::new(), &manifest, &request, KEY).unwrap();
    assert_eq!(http.url().as_str(), ENDPOINT);
    assert!(http.headers()["authorization"].is_sensitive());
    assert_eq!(http.headers()["accept"], "application/json");
    assert!(!http.headers().contains_key("x-goog-api-key"));
    assert!(!http.headers().contains_key("x-api-key"));
    assert_eq!(request.local_session.as_deref(), Some(SESSION));
    assert_eq!(
        http.body().unwrap().as_bytes().unwrap(),
        request.body.as_bytes()
    );
    assert_eq!(
        serde_json::from_str::<Value>(&request.body).unwrap(),
        json!({
            "model":"deepseek-flash","messages":[{"role":"user","content":"Check my task-list"}],
            "max_tokens":1024,"stream":false,"thinking":{"type":"disabled"}
        })
    );
    assert!(relay::upstream(&reqwest::Client::new(), &manifest, &request, "unapproved").is_err());
}

#[test]
fn r1376_local_request_cannot_change_session_fields_or_route_to_another_service() {
    for path in [
        "/v1/taomni/gemini",
        "/v1/taomni/deepseek?x=1",
        "/chat/completions",
        "https://api.deepseek.com/chat/completions",
    ] {
        assert!(project(question(), path, &headers()).is_err());
    }
    for key in [
        "authorization",
        "x-api-key",
        "host",
        "content-type",
        "x-extra",
    ] {
        let mut h = headers();
        h.append(key, HeaderValue::from_static("localhost"));
        assert!(project(question(), LOCAL, &h).is_err());
    }
    for (field, value) in [
        ("text", json!(" ")),
        ("text", json!("sk-1234567890123456789012345")),
        ("model", json!("deepseek-v4-pro")),
        ("temperature", json!(1)),
        ("maxOutputTokens", json!(1023)),
        ("sessionId", json!("not-a-session")),
        ("text", json!("x".repeat(16385))),
        ("tools", json!([])),
    ] {
        let mut request = question();
        request[field] = value;
        assert!(project(request, LOCAL, &headers()).is_err(), "{field}");
    }
}

#[test]
fn r1376_modified_projection_stream_and_embedded_credentials_cannot_pass_the_last_check() {
    let manifest = parse(config()).unwrap();
    for field in ["stream", "beta", "tools", "scope", "missing", "key"] {
        let mut request = project(question(), LOCAL, &headers()).unwrap();
        match field {
            "stream" => request.stream = true,
            "beta" => request.beta = Some("anything".into()),
            "missing" => request.local_session = None,
            "key" => request.body = canonical(&manifest, KEY).unwrap(),
            _ => {
                let mut body: Value = serde_json::from_str(&request.body).unwrap();
                body[field] = json!([]);
                request.body = body.to_string();
            }
        }
        assert!(check(&manifest, &request, KEY).is_err(), "{field}");
    }
}

#[test]
fn r1376_chat_content_and_usage_accept_only_one_complete_assistant_answer() {
    assert_eq!(checked(reply()).unwrap().0.as_str(), "A plain response.");
    for (field, value) in [
        ("/object", json!("chat.completion.chunk")),
        ("/created", json!(0)),
        ("/choices/0/finish_reason", json!("length")),
        ("/choices/0/message/role", json!("tool")),
        ("/choices/0/index", json!(1)),
        ("/choices/0/message/content", json!(KEY)),
        ("/choices/0/message/content", json!("new\u{202e}line")),
        ("/model", json!("deepseek-v4-pro")),
        ("/choices", json!([])),
        ("/id", json!("")),
    ] {
        let mut v = reply();
        *v.pointer_mut(field).unwrap() = value;
        assert!(checked(v).is_err(), "{field}");
    }
    for field in [
        "reasoning_content",
        "tool_calls",
        "images",
        "refusal",
        "audio",
    ] {
        let mut v = reply();
        v["choices"][0]["message"][field] = json!("must not be disclosed");
        assert!(checked(v).is_err());
    }
}

#[test]
fn r1376_do_not_double_count_cache_hits_or_safety_review_and_require_consistent_totals() {
    let usage: Usage = serde_json::from_value(reply()["usage"].clone()).unwrap();
    let counts = usage.checked(7).unwrap();
    assert_eq!(counts.input, 11);
    assert_eq!(counts.output, 7);
    assert_eq!(counts.cache_read, Some(4));
    assert!(counts.cache_write.is_none() && counts.reasoning.is_none());
    assert!(usage.checked(6).is_err());
    for (path, value) in [
        ("/prompt_tokens", json!(10)),
        ("/prompt_tokens", json!(4294967295u32)),
        ("/completion_tokens", json!(0)),
        ("/total_tokens", json!(19)),
        ("/prompt_cache_hit_tokens", json!(3)),
        ("/prompt_cache_miss_tokens", json!(0)),
        ("/prompt_tokens_details/cached_tokens", json!(7)),
        ("/completion_tokens_details/safety_tokens", json!(8)),
        ("/completion_tokens_details/reasoning_tokens", json!(1)),
    ] {
        let mut v = reply();
        *v["usage"].pointer_mut(path).unwrap() = value;
        assert!(checked(v).is_err(), "{path}");
    }
    let mut minimal = reply();
    minimal["usage"]
        .as_object_mut()
        .unwrap()
        .remove("completion_tokens_details");
    assert!(checked(minimal.clone()).is_ok());
    minimal["usage"]["server_tool_use"] = json!({"web_search_requests":1});
    assert!(checked(minimal).is_err());
}

#[test]
fn r1376_duplicate_or_missing_evidence_never_yields_a_partial_answer() {
    for field in ["usage", "id", "model", "system_fingerprint", "choices"] {
        let mut v = reply();
        v.as_object_mut().unwrap().remove(field);
        assert!(checked(v).is_err());
    }
    let raw = reply().to_string();
    for (name, repeated) in [
        ("prompt_tokens", "11"),
        ("index", "0"),
        ("logprobs", "null"),
        ("object", "\"chat.completion\""),
    ] {
        let find = format!("\"{name}\":");
        let malformed = raw.replacen(&find, &format!("{find}{repeated},{find}"), 1);
        assert_ne!(malformed, raw);
        assert!(response(malformed.as_bytes(), &parse(config()).unwrap(), KEY).is_err());
    }
}

#[path = "deepseek_stream_tests.rs"]
mod stream;
