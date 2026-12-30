//! Protocol, delivery and cancellation tests only. No provider or socket.
use super::*;

const PROTOCOL: &str = "taomni.gemini.stream.v1";

fn streaming() -> Value {
    let mut value = config();
    value["protocol"] = json!(PROTOCOL);
    value
}

fn part(text: &str) -> Value {
    json!({"modelVersion":EXAMPLE,"responseId":"private-native-id",
        "candidates":[{"content":{"role":"model","parts":[{"text":text}]},"index":0}]})
}

fn frame(value: Value) -> String {
    format!("data: {value}\r\n\r\n")
}

fn read(bytes: &[u8]) -> Result<String> {
    let m = parse(streaming())?;
    let mut events = api::EventStream::new(&m, KEY)?;
    events.push(bytes)?;
    events.finish().map(|(text, _)| text.to_string())
}

#[test]
fn r736_streaming_requires_a_distinct_signed_protocol_and_cannot_be_selected_by_the_worker() {
    let standard = parse(config()).unwrap();
    let manifest = parse(streaming()).unwrap();
    assert_eq!(manifest.provider(), GOOGLE);
    assert!(manifest.gemini_stream() && !standard.gemini_stream());
    assert_ne!(manifest.rotation_scope(), standard.rotation_scope());
    let project = |value: Value| api::project(&manifest, value.to_string().as_bytes());
    let mut p = project(message()).unwrap();
    assert!(p.stream && p.beta.is_none());
    assert_eq!(p.body, projected(message()).unwrap().body);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let outgoing = relay::upstream(&client, &manifest, &p, KEY).unwrap();
    assert_eq!(
        outgoing.url().as_str(),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-test-model:streamGenerateContent?alt=sse"
    );
    assert_eq!(outgoing.headers()["accept"], "text/event-stream");
    assert!(outgoing.headers()["x-goog-api-key"].is_sensitive());
    assert!(relay::upstream(&client, &standard, &p, KEY).is_err());
    p.stream = false;
    assert!(relay::upstream(&client, &manifest, &p, KEY).is_err());
    let mut extra = message();
    extra["stream"] = json!(true);
    assert!(project(extra).is_err());
    assert!(api::EventStream::new(&standard, KEY).is_err());
    assert!(api::EventStream::new(&manifest, "not-the-key").is_err());
    assert!(api::response(sample().to_string().as_bytes(), &manifest, KEY).is_err());
    for (field, value) in [
        ("maxRequests", json!(2)),
        ("maxOutputTokens", json!(8193)),
        ("protocol", json!("taomni.gemini.stream.v2")),
        ("model", json!("gemini-test?key=another")),
    ] {
        let mut config = streaming();
        config[field] = value;
        assert!(parse(config).is_err());
    }
}

#[test]
fn r736_byte_splits_crlf_and_usage_checkpoints_do_not_duplicate_the_answer_or_final_meter() {
    let mut initial = part("第一段 🌱 ");
    initial["usageMetadata"] = json!({"promptTokenCount":17,"totalTokenCount":17});
    let first = ": ping\r\n\n".to_owned() + &frame(initial);
    let mut second = part("more ");
    second["usageMetadata"] = json!({"promptTokenCount":17,"candidatesTokenCount":2,
        "thoughtsTokenCount":2,"totalTokenCount":21,"cachedContentTokenCount":3});
    let second = frame(second).replace("\r\n", "\n");
    let last = frame(sample());
    let raw = format!("{first}{second}{last}");
    let m = parse(streaming()).unwrap();
    let mut parser = api::EventStream::new(&m, KEY).unwrap();
    for (i, c) in raw.as_bytes().iter().enumerate() {
        let progress = parser.push(&[*c]).unwrap();
        let expected = [first.len(), first.len() + second.len(), raw.len()]
            .into_iter()
            .filter(|&n| n <= i + 1)
            .max()
            .unwrap_or(0);
        assert_eq!(progress, expected as u64);
    }
    assert_eq!(
        parser.finish().unwrap().0.as_str(),
        format!("第一段 🌱 more {TEXT}")
    );
    assert_eq!(
        read(raw.as_bytes()).unwrap(),
        format!("第一段 🌱 more {TEXT}")
    );
    let mut end = sample();
    end["candidates"][0]
        .as_object_mut()
        .unwrap()
        .remove("content");
    assert_eq!(
        read((first + &frame(end.clone())).as_bytes()).unwrap(),
        "第一段 🌱 "
    );
    assert!(read(frame(end).as_bytes()).is_err());
}

#[test]
fn r736_final_stop_requires_framing_eof_and_exactly_one_response_identity() {
    let last = frame(sample());
    let prefix = frame(part("pending "));
    for malformed in [
        prefix.clone(),
        last.trim_end().to_string(),
        format!("{last}{last}"),
        format!("{last}{prefix}"),
        format!("{last}data:"),
        format!("{last}: comment\n\n"),
        format!("event: message\n{last}"),
        format!("id: other\n{last}"),
        format!("retry: 100\n{last}"),
        format!("data: {{}}\ndata: {{}}\n\n{last}"),
        format!("data: [DONE]\n\n{last}"),
        format!("data:\n\n{last}"),
        format!("data:\0\n\n{last}"),
        format!("data:\rtext\n\n{last}"),
        last.replacen(
            "\"finishReason\":",
            "\"finishReason\":\"STOP\",\"finishReason\":",
            1,
        ),
        last.replace("\"STOP\"", "null"),
    ] {
        assert!(read(malformed.as_bytes()).is_err());
    }
    for key in ["responseId", "modelVersion"] {
        let mut changed = sample();
        changed[key] = json!("not-original");
        assert!(read((prefix.clone() + &frame(changed)).as_bytes()).is_err());
    }
    let m = parse(streaming()).unwrap();
    let mut parser = api::EventStream::new(&m, KEY).unwrap();
    parser.push(last.as_bytes()).unwrap();
    assert!(parser.push(b"bad\n").is_err());
    assert!(parser.finish().is_err());
}

#[test]
fn r736_blocked_opaque_or_tool_chunks_and_cross_event_secret_echo_are_never_projected() {
    for bad in [
        "tool",
        "candidate",
        "role",
        "blocked",
        "thought",
        "reason",
        "parts",
        "feedback",
        "index",
    ] {
        let mut first = part("fragment");
        match bad {
            "tool" => {
                first["candidates"][0]["content"]["parts"][0]["functionCall"] =
                    json!({"name":"read"})
            }
            "candidate" => first["candidates"].as_array_mut().unwrap().push(json!({})),
            "role" => first["candidates"][0]["content"]["role"] = json!("user"),
            "blocked" => first["candidates"][0]["safetyRatings"] = json!([{"blocked":true}]),
            "thought" => first["candidates"][0]["content"]["parts"][0]["thought"] = json!(true),
            "reason" => first["candidates"][0]["finishReason"] = json!("MAX_TOKENS"),
            "parts" => first["candidates"][0]["content"]["parts"] = json!([]),
            "feedback" => first["promptFeedback"] = json!({"blockReason":"SAFETY"}),
            _ => first["candidates"][0]["index"] = json!(1),
        }
        assert!(
            read((frame(first) + &frame(sample())).as_bytes()).is_err(),
            "{bad}"
        );
    }
    for (left, right) in [
        (&KEY[..10], &KEY[10..]),
        ("AI", "za1234"),
        ("first", "\u{202e}last"),
    ] {
        let mut end = sample();
        end["candidates"][0]["content"]["parts"][0]["text"] = json!(right);
        assert!(read((frame(part(left)) + &frame(end)).as_bytes()).is_err());
    }
}

#[test]
fn r736_incomplete_decreasing_or_inconsistent_counts_cannot_use_an_earlier_snapshot() {
    let mut partial = part("first");
    partial["usageMetadata"] = sample()["usageMetadata"].clone();
    for key in [
        "absent",
        "prompt",
        "candidate",
        "cached",
        "thought",
        "total",
        "overflow",
        "token",
    ] {
        let mut end = sample();
        let counts = &mut end["usageMetadata"];
        match key {
            "absent" => *counts = Value::Null,
            "prompt" => {
                *counts = json!({"promptTokenCount":18,"candidatesTokenCount":4,"thoughtsTokenCount":5,"totalTokenCount":27,"cachedContentTokenCount":3})
            }
            "candidate" => {
                *counts = json!({"promptTokenCount":17,"candidatesTokenCount":3,"thoughtsTokenCount":6,"totalTokenCount":26,"cachedContentTokenCount":3})
            }
            "cached" => counts["cachedContentTokenCount"] = json!(4),
            "thought" => {
                *counts = json!({"promptTokenCount":17,"candidatesTokenCount":6,"thoughtsTokenCount":4,"totalTokenCount":27,"cachedContentTokenCount":3})
            }
            "total" => counts["totalTokenCount"] = json!(25),
            "overflow" => counts["thoughtsTokenCount"] = json!(u32::MAX),
            _ => end["candidates"][0]["tokenCount"] = json!(3),
        }
        assert!(
            read((frame(partial.clone()) + &frame(end)).as_bytes()).is_err(),
            "{key}"
        );
    }
}

#[test]
fn r736_bounded_events_reject_invalid_utf8_oversized_lines_text_and_input() {
    for malformed in [
        vec![0xff, b'\n'],
        vec![b'a'; 512 * 1024 + 1],
        vec![b' '; 8 * 1024 * 1024 + 1],
    ] {
        assert!(read(&malformed).is_err());
    }
    let large = "a".repeat(32768);
    assert!(read((frame(part(&large)) + &frame(sample())).as_bytes()).is_err());
    let m = parse(streaming()).unwrap();
    let mut parser = api::EventStream::new(&m, KEY).unwrap();
    let data = frame(part("a"));
    for _ in 0..8192 {
        parser.push(data.as_bytes()).unwrap();
    }
    assert!(parser.push(frame(sample()).as_bytes()).is_err());
}

async fn authorized() -> (
    Fixture,
    review::Registration,
    review::Permit,
    access::Receipt,
) {
    let f = fixture_for(&std::env::current_exe().unwrap(), None, streaming())
        .await
        .0;
    connect(&f, TURN);
    // The same prompt through the non-streaming protocol is not authorized.
    assert!(review::request(f.state.clone(), projected(message()).unwrap()).is_err());
    let post = api::project(&f.state.manifest, message().to_string().as_bytes()).unwrap();
    let (registration, rx) = review::request(f.state.clone(), post).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    assert_eq!(view["endpoint"], f.state.manifest.endpoint());
    assert_eq!(view["responseStream"], true);
    assert_eq!(view["verifiedBytes"], 0);
    assert_eq!(view["ceiling"]["requests"], 1);
    let yes = f.approve(&view);
    assert_eq!(f.call("main", yes.clone()).unwrap()["status"], "accepted");
    assert!(f.call("main", yes).is_err());
    let permit = rx.await.unwrap();
    let receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    (f, registration, permit, receipt)
}

#[tokio::test]
async fn r736_only_the_owner_after_idle_reads_a_complete_stream_and_only_json_ack_reaches_the_cli()
{
    let (f, registration, permit, receipt) = authorized().await;
    let bound = &registration.challenge;
    let before = delivery_tests::account_page(&f, "main").unwrap()["items"][0].clone();
    let mut events = api::EventStream::new(&f.state.manifest, KEY).unwrap();
    let prefix = frame(part("Open "));
    let count = events.push(prefix.as_bytes()).unwrap();
    bound
        .stream_bytes
        .store(count, std::sync::atomic::Ordering::Release);
    let progress = f.call("main", Value::Null).unwrap();
    assert_eq!(progress["status"], "sending");
    assert_eq!(progress["responseStream"], true);
    assert_eq!(progress["verifiedBytes"], prefix.len());
    for field in ["text", "key", "body", "responseId", "usageMetadata"] {
        assert!(progress.get(field).is_none());
    }
    events.push(frame(sample()).as_bytes()).unwrap();
    let received =
        relay::complete_gemini(bound, &permit, receipt, events.finish().unwrap()).unwrap();
    assert_eq!(received.headers()["content-type"], "application/json");
    let bytes = axum::body::to_bytes(received.into_body(), 64)
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), br#"{"received":true}"#);
    drop(registration);
    let wait = f.call("main", Value::Null).unwrap();
    assert_eq!(wait["status"], "awaitingGeminiIdle");
    assert!(wait.get("text").is_none());
    idle(&f);
    let answer = f.call("main", Value::Null).unwrap();
    assert_eq!(answer["status"], "geminiResult");
    assert_eq!(answer["text"], format!("Open {TEXT}"));
    assert_eq!(progress["operationId"], answer["operationId"]);
    assert!(f.call("other", Value::Null).is_err());
    let after = delivery_tests::account_page(&f, "main").unwrap()["items"][0].clone();
    assert_eq!(
        after["gatewayUsage"],
        json!({"requests":1,"measured":1,
        "inputTokens":17,"outputTokens":9,"reasoning":5,"cacheRead":3,"cacheWrite":null})
    );
    for field in [
        "heldScopes",
        "settledNano",
        "maxHoldNano",
        "records",
        "invoice",
    ] {
        assert_eq!(after[field], before[field], "{field}");
    }
    for secret in [TEXT, "private-native-id", KEY, TURN] {
        assert!(!after.to_string().contains(secret));
    }
    assert_eq!(
        finish(&f, "main", report(&answer, true)).unwrap()["status"],
        "reportAccepted"
    );
}

#[tokio::test]
async fn r736_stream_abort_invalid_trailer_or_loss_of_authority_cannot_publish_or_retry() {
    for action in ["trailer", "abort", "vault"] {
        let (f, registration, permit, receipt) = authorized().await;
        let bound = &registration.challenge;
        let mut events = api::EventStream::new(&f.state.manifest, KEY).unwrap();
        events.push(frame(sample()).as_bytes()).unwrap();
        if action == "trailer" {
            assert!(events.push(b"data: {}\n\n").is_err());
            assert!(events.finish().is_err());
            drop(receipt);
        } else {
            if action == "abort" {
                bound.abort.cancel();
            } else {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            assert!(
                relay::complete_gemini(bound, &permit, receipt, events.finish().unwrap()).is_err()
            );
        }
        drop(registration);
        if action != "vault" {
            let terminal = f.call("main", Value::Null).unwrap();
            assert_eq!(terminal["status"], "unknown");
            assert!(terminal.get("text").is_none());
            let post = api::project(&f.state.manifest, message().to_string().as_bytes()).unwrap();
            assert!(review::request(f.state.clone(), post).is_err());
        }
        let store = f.owner.store_guard().unwrap();
        assert!(store.conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM gemini_response_usage)
                AND EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?1 AND state='reserved')",
            [&f.state.dispatch],|r|r.get::<_,bool>(0)).unwrap());
    }
}

#[tokio::test]
async fn r736_stream_throttling_keeps_the_original_account_wide_recheck_gate() {
    let (f, registration, _permit, mut receipt) = authorized().await;
    let mut headers = HeaderMap::new();
    headers.insert("retry-after", HeaderValue::from_static("75"));
    relay::gemini_limit(&mut receipt, &headers).unwrap();
    drop(registration);
    let view = accounts::execute(
        &f.owner,
        "main",
        f.state.epoch,
        serde_json::from_value(json!({"provider":GOOGLE,"generation":"g"})).unwrap(),
    )
    .unwrap();
    let limit = &view["items"][0]["limit"];
    assert_eq!(limit["phase"], "waiting");
    assert_eq!(limit["source"], "generateContent");
    assert_eq!(
        limit["retryAtMs"].as_i64().unwrap() - limit["observedAtMs"].as_i64().unwrap(),
        75000
    );
    let post = api::project(&f.state.manifest, message().to_string().as_bytes()).unwrap();
    assert!(review::request(f.state.clone(), post).is_err());
}
