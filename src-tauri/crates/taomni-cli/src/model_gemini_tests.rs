use super::*;

const SID: &str = "4b115721-7656-4d90-940c-8b6cd4c5cda2";
const MODEL: &str = "gemini-reviewed";
fn packets() -> [Value; 3] {
    [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":1,"clientCapabilities":{},
            "clientInfo":{"name":"taomni-orch","version":env!("CARGO_PKG_VERSION")}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/work","mcpServers":[]}}),
        json!({"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{
            "sessionId":SID,"prompt":[{"type":"text","text":"How many days are in a week?"}]}}),
    ]
}

fn lines(messages: impl IntoIterator<Item = Value>) -> String {
    messages.into_iter().map(|m| format!("{m}\n")).collect()
}

fn drive(raw: &str, accept: bool) -> (bool, Vec<Value>, Vec<Value>) {
    let mut calls = Vec::new();
    let mut out = Vec::new();
    let mut input = io::Cursor::new(raw.as_bytes());
    let plan = Plan::checked("google-gemini", MODEL, "2048", &["--acp".into()]).unwrap();
    let done = serve(&mut input, &mut out, &plan, "/work", SID, |body| {
        calls.push(body.clone());
        accept
    })
    .is_some();
    let replies = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|v| serde_json::from_str(v).unwrap())
        .collect();
    (done, calls, replies)
}

#[test]
fn r601_paired_gemini_uses_one_text_turn_with_no_checkout_or_token_in_the_acknowledgement() {
    let input = lines(packets());
    let (done, calls, replies) = drive(&input, true);
    assert!(done);
    assert_eq!(
        calls,
        [json!({"model":MODEL,"maxOutputTokens":2048,"sessionId":SID,
        "text":"How many days are in a week?"})]
    );
    assert_eq!(replies.len(), 3);
    assert_eq!(
        replies[0]["result"]["agentCapabilities"],
        json!({"loadSession":false})
    );
    assert_eq!(replies[0]["result"]["authMethods"], json!([]));
    assert_eq!(replies[1]["result"], json!({"sessionId":SID}));
    assert_eq!(
        replies[2],
        json!({"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}})
    );
    let encoded = json!(replies).to_string();
    for value in ["How many", "/work", "lease", "auth.json", "googleapis.com"] {
        assert!(!encoded.contains(value));
    }
    let (done, calls, replies) = drive(&input, false);
    assert!(!done);
    assert_eq!(calls.len(), 1);
    assert_eq!(replies[2]["result"]["stopReason"], "error");
    let (done, calls, replies) = drive(&format!("{input}{input}"), true);
    assert!(!done);
    assert_eq!(calls.len(), 1);
    assert_eq!(replies.len(), 3);
}

#[test]
fn r601_rejects_rebound_sessions_tools_additional_parts_or_mismatched_protocol_before_delivery() {
    let mut changes = vec![
        (0, "/params/protocolVersion", json!(2)),
        (
            0,
            "/params/clientCapabilities",
            json!({"fs":{"writeTextFile":true}}),
        ),
        (0, "/params/clientInfo/name", json!("guest")),
        (0, "/params/clientInfo/version", json!("0.0.0")),
        (1, "/method", json!("session/load")),
        (1, "/params/cwd", json!("/other")),
        (1, "/params/mcpServers", json!([{"name":"foreign"}])),
        (2, "/params/sessionId", json!("foreign")),
        (2, "/params/prompt", json!([])),
        (
            2,
            "/params/prompt",
            json!([{"text":"one","type":"text"},{"text":"two","type":"text"}]),
        ),
        (2, "/params/prompt/0/type", json!("resource")),
        (2, "/params/prompt/0/text", json!("a\0b")),
        (2, "/params/prompt/0/text", json!("a".repeat(16385))),
        (
            2,
            "/params/prompt/0/text",
            json!("a".repeat(MAX_PACKET as usize)),
        ),
        (2, "/params/prompt/0/text", json!("  ")),
        (2, "/id", json!(2)),
        (2, "/id", json!("3")),
        (2, "/jsonrpc", json!("1.0")),
    ];
    for (n, pointer, value) in changes.drain(..) {
        let mut frames = packets();
        *frames[n].pointer_mut(pointer).unwrap() = value;
        let (done, calls, _) = drive(&lines(frames), true);
        assert!(!done && calls.is_empty(), "{pointer}");
    }
    for name in [
        "file",
        "attachment",
        "url",
        "headers",
        "model",
        "apiKey",
        "tools",
    ] {
        let mut frames = packets();
        frames[2]["params"]["prompt"][0][name] = json!(true);
        assert!(drive(&lines(frames), true).1.is_empty());
    }
    let raw = lines(packets());
    assert!(drive(raw.trim_end(), true).1.is_empty());
    let duplicate = raw.replace("\"id\":3", "\"id\":3,\"id\":3");
    assert_ne!(raw, duplicate);
    assert!(drive(&duplicate, true).1.is_empty());
}

#[test]
fn r601_input_limits_and_arguments_cannot_select_another_program_or_network_destination() {
    let args = vec!["--acp".to_owned()];
    assert_eq!(arguments(MODEL, "8192", &args), Some(8192));
    for limit in ["0", "8193", "-1", "01", " 1", "1.5"] {
        assert!(arguments(MODEL, limit, &args).is_none());
    }
    for model in [
        "",
        "gemini-",
        "claude-version",
        "gemini-../other",
        "gemini-v1.",
        "gemini-a?key=b",
        "gemini-X",
    ] {
        assert!(arguments(model, "100", &args).is_none());
    }
    assert!(arguments(MODEL, "100", &[]).is_none());
    for extra in [
        "--model",
        "--prompt",
        "--base-url",
        "--args",
        "--acp",
        "--resume",
    ] {
        assert!(arguments(MODEL, "100", &["--acp".into(), extra.into()]).is_none());
    }
}

#[test]
fn r601_the_local_provider_socket_must_acknowledge_the_complete_bounded_reply() {
    let good = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\ncontent-length: 17\r\ncache-control: no-store\r\n\r\n{\"received\":true}";
    assert!(acknowledged(good.as_bytes()));
    for packet in [
        good.replace("200 OK", "403 Forbidden"),
        good.replace("17", "18"),
        good.replace("17", "17\r\nContent-Length: 17"),
        good.replace("17", "17\r\nTransfer-Encoding: chunked"),
        good.replace("application/json", "text/plain"),
        good.replace("true", "false"),
        good.replace("true", "true,\"extra\":\"private\""),
        format!("{good}x"),
        format!("{good}{good}"),
        "a".repeat(8193),
    ] {
        assert!(!acknowledged(packet.as_bytes()));
    }
}

#[test]
fn r1376_chat_bridge_cannot_select_a_different_model_service_or_limit() {
    let args = ["--acp".to_string()];
    for model in ["deepseek-flash", "deepseek-v4-pro"] {
        let plan = Plan::checked("deepseek", model, "8192", &args).unwrap();
        assert_eq!(plan.path, "/v1/taomni/deepseek");
        assert_eq!(plan.agent, "DeepSeek API");
        assert!(Plan::checked("google-gemini", model, "1", &args).is_none());
        assert!(Plan::checked("deepseek-coder", model, "1", &args).is_none());
        assert!(
            Plan::checked("deepseek", model, "1", &["--acp".into(), "--load".into()]).is_none()
        );
        for bad in ["01", "0", "8193", "-1", "1.5"] {
            assert!(Plan::checked("deepseek", model, bad, &args).is_none());
        }
    }
    for bad in [
        "gemini-reviewed",
        "DeepSeek API",
        "deepseek-chat",
        "deepseek-flash/other",
        "deepseek-v4-pro\n",
    ] {
        assert!(Plan::checked("deepseek", bad, "8192", &args).is_none());
    }
}

#[test]
fn r1376_private_chat_peer_submits_the_single_question_but_never_the_answer() {
    let plan = Plan::checked("deepseek", "deepseek-flash", "120", &["--acp".into()]).unwrap();
    for accept in [false, true] {
        let mut out = Vec::new();
        let mut input = io::Cursor::new(lines(packets()).into_bytes());
        let mut calls = 0;
        let result = serve(&mut input, &mut out, &plan, "/work", SID, |request| {
            calls += 1;
            assert_eq!(
                *request,
                json!({"model":"deepseek-flash","maxOutputTokens":120,"sessionId":SID,
                "text":"How many days are in a week?"})
            );
            accept
        });
        assert_eq!(calls, 1);
        assert_eq!(result.is_some(), accept);
        let replies = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["agentInfo"]["name"], "taomni-deepseek");
        assert_eq!(replies[1]["result"], json!({"sessionId":SID}));
        assert_eq!(
            replies[2]["result"],
            json!({"stopReason":if accept {"end_turn"}else{"error"}})
        );
    }
}
