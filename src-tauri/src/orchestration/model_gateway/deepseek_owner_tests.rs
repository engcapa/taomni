use super::*;
use crate::orchestration::model_gateway::{deepseek, gemini as local};

const SID: &str = "3ca47fe2-fc63-4daf-8c14-cbbc70543699";
const AGENT: &str = "DeepSeek API";

pub(super) fn config() -> Value {
    let mut spec = gemini::config();
    spec["protocol"] = json!("taomni.deepseek.chat.v1");
    spec["model"] = json!("deepseek-flash");
    spec
}

fn request(f: &Fixture, text: &str, sid: &str) -> contract::Projection {
    local::project(
        &f.state.manifest,
        json!({
            "model":"deepseek-flash","maxOutputTokens":256,"sessionId":sid,"text":text
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap()
}

async fn ready() -> Fixture {
    let f = fixture_for(&std::env::current_exe().unwrap(), None, config())
        .await
        .0;
    assert!(f.state.current().is_err());
    gemini::connect(&f, SID);
    assert!(f.state.current().is_ok());
    assert!(
        !f.root
            .path()
            .join("provider-homes")
            .join(&f.state.dispatch)
            .join("credential.json")
            .exists()
    );
    f
}

async fn delivered(f: &Fixture) {
    let (registration, rx) = review::request(f.state.clone(), request(f, "review", SID)).unwrap();
    assert!(f.call("floating", Value::Null).is_err());
    let offer = f.call("main", Value::Null).unwrap();
    assert_eq!(offer["ceiling"]["totalNanoUsd"], "20");
    assert_eq!(offer["endpoint"], deepseek::ENDPOINT);
    assert_eq!(offer["provider"], "deepseek");
    assert_eq!(offer["responseStream"], false);
    assert_eq!(
        offer["body"],
        deepseek::canonical(&f.state.manifest, "review").unwrap()
    );
    for private in [KEY, SID, "broker-alpha"] {
        assert!(!offer.to_string().contains(private));
    }
    let decision = f.approve(&offer);
    assert!(f.call("floating", decision.clone()).is_err());
    assert_eq!(
        f.call("main", decision.clone()).unwrap()["status"],
        "accepted"
    );
    assert!(f.call("main", decision).is_err());
    let permit = rx.await.unwrap();
    let mut receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    let bytes=json!({"id":"private-response-314","object":"chat.completion","model":"deepseek-flash",
        "created":123,"system_fingerprint":"private-model-stamp",
        "choices":[{"index":0,"message":{"role":"assistant","content":"Approved evidence."},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":15,"completion_tokens":8,"total_tokens":23,
            "prompt_tokens_details":{"cached_tokens":3},"prompt_cache_hit_tokens":3,"prompt_cache_miss_tokens":12}}).to_string();
    let (text, reading) = deepseek::response(bytes.as_bytes(), &f.state.manifest, KEY).unwrap();
    receipt.attach(reading).unwrap();
    assert!(review::save_gemini(&registration.challenge, text.clone()).is_err());
    receipt.finalize("confirmed").unwrap();
    review::save_gemini(&registration.challenge, text).unwrap();
    drop(registration);
    let waiting = f.call("main", Value::Null).unwrap();
    assert_eq!(waiting["status"], "awaitingDeepSeekIdle");
    assert!(waiting.get("text").is_none());
    assert!(review::request(f.state.clone(), request(f, "review", SID)).is_err());
    gemini::idle(f);
}

#[tokio::test]
async fn r1376_only_the_original_personal_plan_can_spend_the_single_request() {
    let f = ready().await;
    let dispatch = &f.state.dispatch;
    {
        let db = f.owner.store_guard().unwrap();
        assert!(
            db.reviewed_owner_model("deepseek", Some(&f.state.run), Some(dispatch))
                .unwrap()
        );
        assert!(
            !db.reviewed_gemini(Some(&f.state.run), Some(dispatch))
                .unwrap()
        );
        assert!(
            !db.reviewed_owner_model("deepseek", Some("other"), Some(dispatch))
                .unwrap()
        );
        assert!(
            !db.reviewed_owner_model("other", Some(&f.state.run), None)
                .unwrap()
        );
        let destinations: String = db
            .conn
            .query_row(
                "SELECT destinations_json FROM grants WHERE dispatch_id=?1",
                [dispatch],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&destinations).unwrap(),
            json!(["local:workspace", "model:deepseek"])
        );
    }
    assert!(review::request(f.state.clone(), request(&f, "replacement", SID)).is_err());
    assert!(
        review::request(
            f.state.clone(),
            request(&f, "review", "f8f4aaca-0996-4ceb-bdab-a650eb33c5d7")
        )
        .is_err()
    );
    let (pending, _rx) = review::request(f.state.clone(), request(&f, "review", SID)).unwrap();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE runs SET objective='changed' WHERE id=?1",
            [&f.state.run],
        )
        .unwrap();
    assert!(f.call("main", Value::Null).is_err());
    assert!(f.state.current().is_err());
    drop(pending);
}

#[tokio::test]
async fn r1376_deepseek_reply_requires_idle_and_only_the_original_owner_can_finish_it_once() {
    for accepted in [false, true] {
        let f = ready().await;
        delivered(&f).await;
        let view = f.call("main", Value::Null).unwrap();
        assert_eq!(view["status"], "deepSeekResult");
        assert_eq!(view["text"], "Approved evidence.");
        assert_eq!(view["provider"], "deepseek");
        assert!(view.get("dialog").is_none());
        for private in [
            "private-response-314",
            "private-model-stamp",
            KEY,
            SID,
            "broker-alpha",
        ] {
            assert!(!view.to_string().contains(private));
        }
        let report = gemini::report(&view, accepted);
        assert!(gemini::finish(&f, "floating", report.clone()).is_err());
        let mut changed = report.clone();
        changed["taskId"] = json!("other");
        assert!(gemini::finish(&f, "main", changed).is_err());
        let receipt = gemini::finish(&f, "main", report.clone()).unwrap();
        assert_eq!(receipt["status"], "reportAccepted");
        assert_eq!(
            receipt["outcome"],
            if accepted { "succeeded" } else { "failed" }
        );
        for key in [
            "dispatchId",
            "taskId",
            "review",
            "operationId",
            "generation",
        ] {
            assert_eq!(receipt[key], view[key]);
        }
        assert!(gemini::finish(&f, "main", report).is_err());
    }
}

#[tokio::test]
async fn r1376_usage_is_pinned_to_its_only_dispatch_and_cannot_be_replaced_or_erased() {
    let f = ready().await;
    delivered(&f).await;
    let view = f.call("main", Value::Null).unwrap();
    let db = f.owner.store_guard().unwrap();
    let (input, output, cached, id): (u32, u32, u32, String) = db
        .conn
        .query_row(
            "SELECT input_tokens,output_tokens,cache_read,response_ref FROM deepseek_response_usage
        WHERE dispatch_id=?1 AND operation_id=?2 AND provider='deepseek' AND epoch=1",
            [
                f.state.dispatch.as_str(),
                view["operationId"].as_str().unwrap(),
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((input, output, cached), (15, 8, 3));
    assert_eq!(id.len(), 64);
    assert!(!id.contains("private-response"));
    for sql in [
        "UPDATE deepseek_response_usage SET input_tokens=1",
        "DELETE FROM deepseek_response_usage",
        "INSERT OR REPLACE INTO deepseek_response_usage SELECT * FROM deepseek_response_usage",
    ] {
        assert!(db.conn.execute(sql, []).is_err(), "{sql}");
    }
    assert_eq!(
        db.conn
            .query_row("SELECT count(*) FROM all_model_response_usage", [], |r| r
                .get::<_, u32>(
                0
            ))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn r1376_original_and_canonical_caps_both_apply_without_charging_the_cli_or_gemini() {
    let f = ready().await;
    let mut db = f.owner.store_guard().unwrap();
    for source in [
        "source:deepseek",
        "source:DeepSeek API",
        "source:google-gemini",
        "source:deepseek-coder",
        "source:acp",
    ] {
        db.set_budget_policy(source, 100_000, None, 100).unwrap();
    }
    let keys = db
        .matching_budget_scopes(Some(&f.state.run), AGENT, "local", None)
        .unwrap();
    assert!(keys.iter().any(|s| s == "source:deepseek"));
    assert!(keys.iter().any(|s| s == "source:DeepSeek API"));
    assert!(!keys.iter().any(|s| matches!(
        s.as_str(),
        "source:acp" | "source:google-gemini" | "source:deepseek-coder"
    )));
}

#[test]
fn r1376_the_owned_api_cannot_use_a_pty_alias_generic_acp_binary_or_callers_model() {
    use crate::orchestration::supervisor_actors::resolve_provider_model;
    assert!(resolve_provider_model("DeepSeek", None).is_err());
    assert!(resolve_provider_model(AGENT, Some("deepseek-flash")).is_err());
    assert!(resolve_provider_model("ACP · DeepSeek", None).is_err());
    let actor = resolve_provider_model(AGENT, None).unwrap();
    assert_eq!(actor.provider_instance, "deepseek");
    assert_eq!(
        crate::orchestration::usage_ledger::canonical_provider_instance(AGENT),
        "deepseek"
    );
    assert!(!crate::orchestration::provider_label::policy_covers(
        "deepseek",
        "ACP · Gemini"
    ));
    assert!(crate::orchestration::provider_label::policy_covers(
        "deepseek", AGENT
    ));
}

#[tokio::test]
async fn r1516_streaming_approval_exposes_only_progress_and_records_one_final_reading() {
    use crate::orchestration::model_gateway::owner_events::EventStream;
    let mut spec = config();
    spec["protocol"] = json!("taomni.deepseek.chat.stream.v1");
    let f = fixture_for(&std::env::current_exe().unwrap(), None, spec)
        .await
        .0;
    gemini::connect(&f, SID);
    let (registration, rx) = review::request(f.state.clone(), request(&f, "review", SID)).unwrap();
    let challenge = &registration.challenge;
    let offer = f.call("main", Value::Null).unwrap();
    assert_eq!(offer["responseStream"], true);
    assert_eq!(offer["verifiedBytes"], 0);
    assert_eq!(
        offer["body"],
        deepseek::canonical(&f.state.manifest, "review").unwrap()
    );
    let approval = f.approve(&offer);
    assert!(f.call("floating", approval.clone()).is_err());
    assert_eq!(f.call("main", approval).unwrap()["status"], "accepted");
    let permit = rx.await.unwrap();
    let receipt = access::Receipt::issue(challenge, &permit).unwrap();
    let mut events = EventStream::new(&f.state.manifest, KEY).unwrap();
    let mut frame = json!({"id":"original-upstream-id","object":"chat.completion.chunk",
        "model":"deepseek-flash","system_fingerprint":"test-server","created":123,
        "choices":[{"index":0,"delta":{"role":"assistant","content":"Approved evidence."},"finish_reason":null}],
        "usage":null});
    let count = events
        .push(format!("data: {frame}\n\n").as_bytes())
        .unwrap();
    challenge
        .stream_bytes
        .store(count, std::sync::atomic::Ordering::Release);
    let progress = f.call("main", Value::Null).unwrap();
    assert_eq!(progress["status"], "sending");
    assert_eq!(progress["responseStream"], true);
    assert_eq!(progress["verifiedBytes"], count);
    assert!(progress.get("body").is_none() && progress.get("text").is_none());
    for private in [SID, KEY, "original-upstream-id", "Approved evidence."] {
        assert!(!progress.to_string().contains(private));
    }
    frame["choices"][0]["delta"] = json!({});
    frame["choices"][0]["finish_reason"] = json!("stop");
    frame["usage"] = json!({"prompt_tokens":15,"completion_tokens":8,"total_tokens":23,
        "prompt_tokens_details":{"cached_tokens":3},"prompt_cache_hit_tokens":3,"prompt_cache_miss_tokens":12});
    events
        .push(format!("data: {frame}\n\ndata: [DONE]\n\n").as_bytes())
        .unwrap();
    let ack = relay::complete_owner(challenge, &permit, receipt, events.finish().unwrap()).unwrap();
    assert_eq!(ack.headers()["content-type"], "application/json");
    let body = axum::body::to_bytes(ack.into_body(), 64).await.unwrap();
    assert_eq!(&body[..], br#"{"received":true}"#);
    drop(registration);
    let wait = f.call("main", Value::Null).unwrap();
    assert_eq!(wait["status"], "awaitingDeepSeekIdle");
    assert!(wait.get("text").is_none());
    gemini::idle(&f);
    let result = f.call("main", Value::Null).unwrap();
    assert_eq!(result["status"], "deepSeekResult");
    assert_eq!(result["text"], "Approved evidence.");
    assert_eq!(result["operationId"], offer["operationId"]);
    let expected:(u32,u32,u32,u32)=f.owner.store_guard().unwrap().conn.query_row(
        "SELECT COUNT(*),sum(input_tokens),sum(output_tokens),sum(cache_read) FROM deepseek_response_usage
            WHERE dispatch_id=?1 AND operation_id=?2 AND provider='deepseek'",
        [f.state.dispatch.as_str(),offer["operationId"].as_str().unwrap()],
        |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();
    assert_eq!(expected, (1, 15, 8, 3));
    let report = gemini::report(&result, true);
    assert!(gemini::finish(&f, "floating", report.clone()).is_err());
    assert_eq!(
        gemini::finish(&f, "main", report.clone()).unwrap()["outcome"],
        "succeeded"
    );
    assert!(gemini::finish(&f, "main", report).is_err());
}
