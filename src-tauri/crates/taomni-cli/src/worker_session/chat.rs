use super::{Value, operation, size};

pub(super) const CHAT: &str = "llm.chat";

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    size(body, 7)
        && body["action"] == CHAT
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && matches!(
            body["modelId"].as_str(),
            Some("qwen3-0-6b-q8-0" | "qwen3-1-7b-q8-0" | "qwen3-4b-q4-k-m")
        )
        && body["text"].as_str().is_some_and(|s| {
            !s.trim().is_empty()
                && s.len() <= 4096
                && !s.contains("<|")
                && !s.contains("|>")
                && !s.to_ascii_lowercase().contains("<think")
                && !s.to_ascii_lowercase().contains("</think")
                && !s.chars().any(|c| {
                    c.is_control() && !matches!(c, '\n' | '\t')
                        || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{fffd}')
                })
        })
        && body["inputTokens"]
            .as_u64()
            .is_some_and(|n| (1..=896).contains(&n))
        && body["outputTokens"]
            .as_u64()
            .is_some_and(|n| (1..=128).contains(&n) && body["limited"].as_bool() == Some(n == 128))
}

#[test]
fn r366_worker_can_only_claim_a_bounded_selected_answer_once_by_operation_id() {
    use serde_json::json;
    let id = "90000000-0000-4000-8000-000000000001";
    let name = "local-chat-result";
    let mut args = [
        "orchestration",
        name,
        "--operation-id",
        id,
        "--lease-stdin",
        "--json",
    ]
    .map(str::to_owned)
    .to_vec();
    let (_, expected) = super::parse(name, &args).unwrap();
    assert_eq!(expected, json!({"action":CHAT,"operationId":id}));
    let correct = json!({"action":CHAT,"operationId":id,"modelId":"qwen3-1-7b-q8-0",
        "text":"example","inputTokens":64,"outputTokens":12,"limited":false});
    assert!(valid(&expected, &correct));
    for (key, value) in [
        ("operationId", json!("other")),
        ("action", json!("notes.read")),
        ("inputTokens", json!(897)),
        ("outputTokens", json!(128)),
        ("text", json!("<think>private")),
        ("modelId", json!("/tmp/model")),
        ("path", json!("/tmp/source")),
    ] {
        let mut other = correct.clone();
        other[key] = value;
        assert!(!valid(&expected, &other));
    }
    args.extend(["--prompt".to_owned(), "never forwarded".to_owned()]);
    assert!(super::parse(name, &args).is_err());
}
