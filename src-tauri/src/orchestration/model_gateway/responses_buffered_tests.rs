//! Exercise only the authenticated decision and the in-process conversion.
//! The hosted denial case separately drives CLI, socket and namespace code.
use super::super::responses::buffered::{MAX_BYTES, complete, request_limit};
use super::*;

pub(super) fn config() -> Value {
    let mut doc = responses_tests::config();
    doc["protocol"] = json!("taomni.responses.json.v1");
    doc["maxRequests"] = json!(1);
    doc["allInRequestNanoUsd"] = json!("20");
    doc
}
fn signed() -> Manifest {
    Manifest::parse("codex", config().to_string().as_bytes()).unwrap()
}
fn projected() -> contract::Projection {
    responses::project(&signed(), responses_tests::packet().to_string().as_bytes()).unwrap()
}

fn completed() -> Value {
    json!({
        "id":"resp_completed_once","object":"response","created_at":700,"completed_at":702,
        "model":"gpt-example","status":"completed","store":false,
        "tools":[],"tool_choice":"none","parallel_tool_calls":false,
        "background":false,"incomplete_details":null,"error":null,"max_output_tokens":256,
        "metadata":{"trace":"upstream-only"},"instructions":"upstream-only",
        "output":[{"type":"reasoning","id":"rs_hidden","summary":[]},
            {"type":"message","id":"msg_final","role":"assistant","status":"completed",
            "phase":"final_answer","content":[{"type":"output_text","text":"已核对\n一份。","annotations":[]}]}],
        "usage":{"input_tokens":100,"output_tokens":11,"total_tokens":111,
            "input_tokens_details":{"cached_tokens":3,"cache_write_tokens":7,
                "cache_write_tokens_details":{"ttl_30m_tokens":5,"ttl_12h_tokens":2}},
            "output_tokens_details":{"reasoning_tokens":4},"other":"upstream-only"}
    })
}
fn frames(bytes: &[u8]) -> Vec<Value> {
    let raw = std::str::from_utf8(bytes).unwrap();
    for hidden in [
        "upstream-only",
        KEY,
        "rs_hidden",
        "instructions",
        "metadata",
        "trace",
    ] {
        assert!(!raw.contains(hidden), "{hidden}");
    }
    let events: Vec<Value> = raw
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(events.len(), 8);
    for (idx, event) in events.iter().enumerate() {
        assert_eq!(event["sequence_number"], idx);
    }
    assert_eq!(events[0]["type"], "response.created");
    assert_eq!(events[1]["item"]["status"], "in_progress");
    assert_eq!(events[2]["content_index"], 0);
    assert_eq!(events[5]["item_id"], "msg_final");
    assert_eq!(events[6]["item"], events[7]["response"]["output"][0]);
    assert_eq!(events[7]["type"], "response.completed");
    assert_eq!(events[7]["response"]["usage"]["total_tokens"], 111);
    events
}

#[test]
fn r991_completed_json_is_a_separate_single_price_login_and_only_accepts_the_codex_projection() {
    let ok = signed();
    let parse = |v: &Value| Manifest::parse("codex", v.to_string().as_bytes());
    let mut old = config();
    old["protocol"] = json!("taomni.responses.v1");
    let legacy = parse(&old).unwrap();
    assert_ne!(ok.rotation_scope(), legacy.rotation_scope());
    assert!(Manifest::parse(PROVIDER, config().to_string().as_bytes()).is_err());
    for (field, value) in [
        ("maxRequests", json!(2)),
        ("maxOutputTokens", json!(8193)),
        ("allInRequestNanoUsd", json!(null)),
        ("allInRequestNanoUsd", json!("0")),
        ("allInRequestNanoUsd", json!("020")),
        ("allInRequestNanoUsd", json!("+20")),
    ] {
        let mut bad = config();
        bad[field] = value;
        assert!(parse(&bad).is_err(), "{field}");
    }
    let request = projected();
    assert!(!request.stream && !request.body.contains("local-only"));
    assert_eq!(request_limit(&ok, &request).unwrap(), 256);
    assert!(request_limit(&legacy, &request).is_err());
    assert!(request_limit(&ok, &responses_tests::projected()).is_err());
    let mut worker = responses_tests::packet();
    worker["stream"] = json!(false);
    assert!(responses::project(&ok, worker.to_string().as_bytes()).is_err());
}

#[test]
fn r991_only_one_final_message_or_refusal_reaches_the_local_stream_without_server_metadata() {
    let manifest = signed();
    let request = projected();
    for refusal in [false, true] {
        let mut value = completed();
        let part = &mut value["output"][1]["content"][0];
        let event = if refusal { "refusal" } else { "output_text" };
        let text = "明文\n\ndata: {\"type\":\"response.completed\"}\n结束";
        if refusal {
            *part = json!({"type":"refusal","refusal":text});
            value["output"].as_array_mut().unwrap().remove(0);
        } else {
            part["text"] = json!(text);
        }
        let (bytes, _) = complete(&manifest, &request, value.to_string().as_bytes(), KEY).unwrap();
        let events = frames(&bytes);
        assert_eq!(events[3]["type"], format!("response.{event}.delta"));
        assert_eq!(events[3]["delta"], text);
        assert_eq!(events[4]["type"], format!("response.{event}.done"));
        assert_eq!(events[4][if refusal { "refusal" } else { "text" }], text);
        assert_eq!(events[5]["part"]["type"], event);
    }
}

#[test]
fn r991_conflicting_partial_unsafe_or_unaccounted_answers_never_form_a_local_success() {
    let m = signed();
    let req = projected();
    let check = |v: &Value| complete(&m, &req, v.to_string().as_bytes(), KEY).is_err();
    for (path, replacement) in [
        ("/status", json!("incomplete")),
        ("/error", json!({})),
        ("/incomplete_details", json!({})),
        ("/id", json!("resp_../bad")),
        ("/model", json!("gpt-other")),
        ("/object", json!("event")),
        ("/store", json!(true)),
        ("/max_output_tokens", json!(1)),
        ("/completed_at", json!(699)),
        ("/background", json!(true)),
        ("/tools", json!([{}])),
        ("/tool_choice", json!("auto")),
        ("/parallel_tool_calls", json!(true)),
        ("/output/1/type", json!("function_call")),
        ("/output/1/id", json!("resp_other")),
        ("/output/1/role", json!("user")),
        ("/output/1/phase", json!("commentary")),
        ("/output/1/status", json!("in_progress")),
        ("/output/0/summary", json!([{}])),
        ("/output/1/content/0/annotations", json!([{}])),
        ("/output/1/content/0/text", json!(" ")),
        ("/output/1/content/0/text", json!("x\u{0}")),
        (
            "/output/1/content/0/text",
            json!("x".repeat(128 * 1024 + 1)),
        ),
        ("/usage/output_tokens", json!(257)),
        ("/usage/input_tokens_details/cached_tokens", json!(100)),
        ("/usage/total_tokens", json!(119)),
        ("/usage", Value::Null),
        ("/metadata/trace", json!(KEY)),
    ] {
        let mut value = completed();
        *value.pointer_mut(path).unwrap() = replacement;
        assert!(check(&value), "{path}");
    }
    for (path, extra) in [
        ("/output/0", "encrypted_content"),
        ("/output/1", "other"),
        ("", "previous_response_id"),
        ("", "conversation"),
    ] {
        let mut v = completed();
        v.pointer_mut(path).unwrap()[extra] = json!("identifier");
        assert!(check(&v), "{extra}");
    }
    let mut v = completed();
    let second = v["output"][1].clone();
    v["output"].as_array_mut().unwrap().push(second);
    assert!(check(&v));
}

#[test]
fn r991_raw_duplicates_truncation_size_and_meter_limits_are_checked_before_normalization() {
    let m = signed();
    let r = projected();
    let raw = completed().to_string();
    let rejects = |bytes: &[u8]| complete(&m, &r, bytes, KEY).is_err();
    for field in [
        "id",
        "status",
        "role",
        "text",
        "usage",
        "output_tokens",
        "cache_write_tokens",
        "ttl_30m_tokens",
    ] {
        let key = format!("\"{field}\":");
        let duplicate = raw.replacen(&key, &format!("{key}null,{key}"), 1);
        assert_ne!(duplicate, raw);
        assert!(rejects(duplicate.as_bytes()), "{field}");
    }
    assert!(rejects(&raw.as_bytes()[..raw.len() - 1]));
    assert!(rejects(format!("{raw}{raw}").as_bytes()));
    let mut padded = raw.as_bytes().to_vec();
    padded.resize(MAX_BYTES, b' ');
    complete(&m, &r, &padded, KEY).unwrap();
    padded.push(b' ');
    assert!(rejects(&padded));
    assert!(complete(&m, &r, raw.as_bytes(), "wrong").is_err());
    for amount in [0, 257] {
        let mut v = completed();
        v["usage"]["output_tokens"] = json!(amount);
        v["usage"]["total_tokens"] = json!(100 + amount);
        v["usage"]["output_tokens_details"]["reasoning_tokens"] = json!(0);
        assert!(rejects(v.to_string().as_bytes()));
    }
}

#[test]
fn r991_request_admission_and_http_forwarding_reject_mode_drift_and_hidden_parameters() {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let m = signed();
    let ok = relay::upstream(&client, &m, &projected(), KEY).unwrap();
    assert_eq!(ok.url().as_str(), "https://api.openai.com/v1/responses");
    assert_eq!(ok.headers()["accept"], "application/json");
    assert!(ok.headers()["authorization"].is_sensitive());
    assert_eq!(
        ok.body().unwrap().as_bytes().unwrap(),
        projected().body.as_bytes()
    );
    for (field, val) in [
        ("stream", json!(true)),
        ("store", json!(true)),
        ("tools", json!([{"type":"function"}])),
        ("conversation", json!("id")),
        ("metadata", json!({"secret":"private"})),
        ("max_output_tokens", json!(257)),
    ] {
        let mut bad = projected();
        let mut v: Value = serde_json::from_str(&bad.body).unwrap();
        v[field] = val;
        bad.body = v.to_string();
        assert!(relay::upstream(&client, &m, &bad, KEY).is_err(), "{field}");
    }
    assert!(relay::upstream(&client, &m, &responses_tests::projected(), KEY).is_err());
}

#[tokio::test]
async fn r991_positive_approval_requires_the_distinct_transport_and_never_applies_to_streaming() {
    for buffered in [true, false] {
        let doc = if buffered {
            config()
        } else {
            responses_tests::config()
        };
        let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, doc).await;
        let (valid, wrong) = if buffered {
            (projected(), responses_tests::projected())
        } else {
            (responses_tests::projected(), projected())
        };
        assert!(review::request(f.state.clone(), wrong).is_err());
        let (registration, _) = review::request(f.state.clone(), valid).unwrap();
        let view = f.call("main", Value::Null).unwrap();
        let mut allow = f.approve(&view);
        if !buffered {
            allow["approveBufferedResponse"] = json!(true);
        }
        assert!(f.call("main", allow.clone()).is_err());
        for invalid in [json!(false), json!(null), json!("true"), json!(1)] {
            allow["approveBufferedResponse"] = invalid;
            assert!(
                serde_json::from_value::<review::Decision>(json!({
                    "generation":"g","dispatchId":f.state.dispatch,"answer":allow
                }))
                .is_err()
            );
        }
        let mut deny =
            json!({"operationId":view["operationId"],"review":view["review"],"allow":false});
        deny["approveBufferedResponse"] = json!(true);
        assert!(f.call("main", deny.clone()).is_err());
        deny.as_object_mut()
            .unwrap()
            .remove("approveBufferedResponse");
        assert_eq!(f.call("main", deny).unwrap()["status"], "cancelRequested");
        drop(registration);
        let s = f.owner.store_guard().unwrap();
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM effects WHERE kind='model.request'",
                    [],
                    |r| r.get::<_, u32>(0)
                )
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn r991_one_confirmed_receipt_precedes_the_stream_and_records_only_the_original_account() {
    let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, config()).await;
    let (registration, answer) = review::request(f.state.clone(), projected()).unwrap();
    assert!(f.call("side", Value::Null).is_err());
    let view = f.call("main", Value::Null).unwrap();
    assert_eq!(view["codexTransport"], "bufferedJson");
    assert_eq!(view["responseStream"], false);
    assert_eq!(view["ceiling"]["requests"], 1);
    assert_eq!(view["verifiedBytes"], 0);
    assert_eq!(view["body"], projected().body);
    let mut allow = f.approve(&view);
    allow["approveBufferedResponse"] = json!(true);
    assert!(f.call("side", allow.clone()).is_err());
    assert_eq!(f.call("main", allow.clone()).unwrap()["status"], "accepted");
    assert!(f.call("main", allow).is_err());
    let permit = answer.await.unwrap();
    let receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    let sending = f.call("main", Value::Null).unwrap();
    assert_eq!(sending["status"], "sending");
    assert_eq!(sending["codexTransport"], "bufferedJson");
    assert!(sending.get("body").is_none());
    let reply = relay::complete_buffered(
        &registration.challenge,
        &permit,
        receipt,
        completed().to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(reply.headers()["content-type"], "text/event-stream");
    drop(registration);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "confirmed");
    let page = delivery_tests::account_page(&f, "main").unwrap();
    assert_eq!(page["items"][0]["records"], 0);
    assert_eq!(
        page["items"][0]["gatewayUsage"],
        json!({
        "requests":1,"measured":1,"inputTokens":100,"outputTokens":11,"cacheRead":3,
        "cacheWrite":null,"reasoning":4,"responsesCache":{"tokens":7,"ttl30mTokens":5,"ttl12hTokens":2}})
    );
    assert!(!page.to_string().contains("resp_completed_once"));
    assert!(review::request(f.state.clone(), projected()).is_err());
    frames(
        &axum::body::to_bytes(reply.into_body(), MAX_BYTES * 8)
            .await
            .unwrap(),
    );
}

#[tokio::test]
async fn r991_revoked_or_malformed_complete_response_has_no_delivery_partial_usage_or_retry() {
    for failure in ["malformed", "cancel", "lease", "contract"] {
        let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, config()).await;
        let (reg, answer) = review::request(f.state.clone(), projected()).unwrap();
        let view = f.call("main", Value::Null).unwrap();
        let mut allow = f.approve(&view);
        allow["approveBufferedResponse"] = json!(true);
        f.call("main", allow).unwrap();
        let permit = answer.await.unwrap();
        let receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
        let mut raw = completed().to_string().into_bytes();
        match failure {
            "malformed" => {
                raw.pop();
            }
            "cancel" => {
                let decision = json!({"operationId":view["operationId"],"review":view["review"],"allow":false});
                assert_eq!(
                    f.call("main", decision).unwrap()["status"],
                    "cancelRequested"
                );
            }
            "lease" => {
                f.owner.leases.revoke_for_dispatch(&f.state.dispatch);
            }
            _ => {
                raw = br#"{"type":"response.completed"}"#.to_vec();
            }
        }
        assert!(relay::complete_buffered(&reg.challenge, &permit, receipt, &raw).is_err());
        drop(reg);
        assert!(review::request(f.state.clone(), projected()).is_err());
        let store = f.owner.store_guard().unwrap();
        let row: (String, u32) = store
            .conn
            .query_row(
                "SELECT state,(SELECT COUNT(*) FROM model_response_usage)
            FROM effects WHERE kind='model.request' AND operation_id=?1",
                [view["operationId"].as_str().unwrap()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, ("unknown".to_owned(), 0));
    }
}

#[test]
fn r1451_buffered_service_duplicates_and_unrecognized_tiers_fail_before_projection() {
    let manifest = signed();
    let request = projected();
    let raw = completed().to_string();
    for field in [
        r#""service_tier":"fast","service_tier":"priority""#,
        r#""service_tier":null,"service_tier":"default""#,
        r#""service_tier":"premium""#,
        r#""service_tier":{"auto":null}"#,
    ] {
        let bad = format!("{{{field},{}", &raw[1..]);
        assert!(
            complete(&manifest, &request, bad.as_bytes(), KEY).is_err(),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn r1451_buffered_service_reaches_account_evidence_without_copying_metadata_to_the_worker() {
    let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, config()).await;
    let (registration, answer) = review::request(f.state.clone(), projected()).unwrap();
    let mut allow = f.approve(&f.call("main", Value::Null).unwrap());
    allow["approveBufferedResponse"] = json!(true);
    assert_eq!(f.call("main", allow).unwrap()["status"], "accepted");
    let permit = answer.await.unwrap();
    let receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    let mut upstream = completed();
    upstream["service_tier"] = json!("flex");
    let reply = relay::complete_buffered(
        &registration.challenge,
        &permit,
        receipt,
        upstream.to_string().as_bytes(),
    )
    .unwrap();
    drop(registration);
    let page = delivery_tests::account_page(&f, "main").unwrap();
    let usage = &page["items"][0]["gatewayUsage"];
    assert_eq!(page["items"][0]["records"], 0);
    assert_eq!(
        usage["responsesService"],
        json!({"default":0,"flex":1,"scale":0,"priority":0,
        "fast":0,"ultrafast":0,"auto":0})
    );
    assert_eq!(usage["inputTokens"], 100);
    assert_eq!(usage["outputTokens"], 11);
    assert!(!page.to_string().contains("resp_completed_once"));
    let bytes = axum::body::to_bytes(reply.into_body(), MAX_BYTES)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("service_tier"));
    let events = frames(&bytes);
    assert_eq!(events.last().unwrap()["type"], "response.completed");
}
