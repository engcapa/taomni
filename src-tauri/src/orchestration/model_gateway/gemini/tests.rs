//! The listener and provider are not started here. Use a real approved
//! task, credential, login selection, budget, receipt and owner decision.
use super::*;
use crate::orchestration::model_gateway::gemini as api;
use rusqlite::params;

#[path = "dialog_tests.rs"]
pub(super) mod dialog_tests;
#[path = "quota_tests.rs"]
mod quota_tests;
#[path = "stream_tests.rs"]
mod stream_tests;

const GOOGLE: &str = "google-gemini";
const EXAMPLE: &str = "gemini-test-model";
const TURN: &str = "180baf7a-b321-46ff-88cc-fab678789bbb";
const TEXT: &str = "Only the original reviewer can read this answer.";

pub(super) fn config() -> Value {
    json!({"protocol":"taomni.gemini.generate.v1","model":EXAMPLE,"maxOutputTokens":256,"maxRequests":1,
        "workerSha256":"b".repeat(64),"cliSha256":"b".repeat(64),"keySha256":contract::digest(KEY.as_bytes()),
        "allInRequestNanoUsd":"20"})
}

fn parse(document: Value) -> Result<Manifest> {
    Manifest::parse(GOOGLE, document.to_string().as_bytes())
}

fn message() -> Value {
    json!({"model":EXAMPLE,"text":"review","sessionId":TURN,"maxOutputTokens":256})
}

fn projected(body: Value) -> Result<contract::Projection> {
    api::project(&parse(config())?, body.to_string().as_bytes())
}

fn sample() -> Value {
    json!({"modelVersion":EXAMPLE,"responseId":"private-native-id",
        "candidates":[{"content":{"role":"model","parts":[{"text":TEXT,"thoughtSignature":"internal"}]},
            "index":0,"finishReason":"STOP","safetyRatings":[{"blocked":false,"category":"test"}]}],
        "usageMetadata":{"promptTokenCount":17,"candidatesTokenCount":4,"thoughtsTokenCount":5,
            "totalTokenCount":26,"cachedContentTokenCount":3,
            "promptTokensDetails":[{"modality":"TEXT","tokenCount":17}],
            "candidatesTokensDetails":[{"modality":"TEXT","tokenCount":4}]}})
}

#[test]
fn r601_manifest_binds_a_single_text_call_to_the_paired_cli_and_own_provider() {
    let original = config();
    let m = parse(original.clone()).unwrap();
    assert_eq!(m.agent(), "ACP · Gemini");
    assert_eq!(m.provider(), GOOGLE);
    assert_eq!(m.destination(), "model:google-gemini");
    assert_eq!(
        m.endpoint(),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-test-model:generateContent"
    );
    for provider in ["gemini", "acp", "acp-v2", "codex", "claude-code"] {
        assert!(Manifest::parse(provider, original.to_string().as_bytes()).is_err());
    }
    for (field, value) in [
        ("model", json!("gemini-v2:generateContent")),
        ("model", json!("gemini-model/..")),
        ("model", json!("gemini-1..0")),
        ("model", json!("gemini-a.")),
        ("maxOutputTokens", json!(8193)),
        ("maxRequests", json!(2)),
        ("cliSha256", json!("c".repeat(64))),
        ("baseUrl", json!("https://example.invalid")),
        ("protocol", json!("taomni.responses.v1")),
    ] {
        let mut body = original.clone();
        body[field] = value;
        assert!(parse(body).is_err(), "{field}");
    }
    let mut next = original;
    next["model"] = json!("gemini-other");
    assert_ne!(m.rotation_scope(), parse(next).unwrap().rotation_scope());
}

#[test]
fn r601_only_the_exact_local_post_can_become_a_google_request() {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers.insert("host", HeaderValue::from_static("localhost"));
    let m = parse(config()).unwrap();
    let path = "/v1/taomni/gemini";
    let bytes = message().to_string();
    let request = |method: Method, path: &str, h: &HeaderMap| {
        contract::project(
            &m,
            &method,
            &path.parse::<Uri>().unwrap(),
            h,
            bytes.as_bytes(),
        )
    };
    for destination in [
        "/v1/messages",
        "/v1/taomni/gemini?x=1",
        "/v1/taomni/gemini/",
        "https://example.invalid/v1/taomni/gemini",
    ] {
        assert!(request(Method::POST, destination, &headers).is_err());
    }
    assert!(request(Method::GET, path, &headers).is_err());
    let post = request(Method::POST, path, &headers).unwrap();
    assert_eq!(post.local_session.as_deref(), Some(TURN));
    assert!(!post.stream && post.beta.is_none());
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let outbound = relay::upstream(&client, &m, &post, KEY).unwrap();
    assert_eq!(outbound.url().as_str(), m.endpoint());
    assert_eq!(outbound.headers()["x-goog-api-key"], KEY);
    assert!(outbound.headers()["x-goog-api-key"].is_sensitive());
    assert!(!outbound.headers().contains_key("authorization"));
    assert!(!outbound.headers().contains_key("x-api-key"));
    assert!(!outbound.url().as_str().contains(KEY));
    assert!(relay::upstream(&client, &m, &post, "wrong-credential").is_err());
    let actual: Value =
        serde_json::from_slice(outbound.body().unwrap().as_bytes().unwrap()).unwrap();
    assert_eq!(
        actual,
        json!({"contents":[{"role":"user","parts":[{"text":"review"}]}],
        "generationConfig":{"candidateCount":1,"responseMimeType":"text/plain","maxOutputTokens":256}})
    );
    for header in [
        "authorization",
        "x-goog-api-key",
        "host",
        "transfer-encoding",
        "x-forwarded-host",
    ] {
        let mut h = headers.clone();
        h.insert(header, HeaderValue::from_static("other"));
        assert!(request(Method::POST, path, &h).is_err(), "{header}");
    }
}

#[test]
fn r601_no_attachments_tools_opaque_instructions_or_ambiguous_prompts() {
    for (field, value) in [
        ("model", json!("gemini-other")),
        ("text", json!(" ")),
        ("text", json!("a".repeat(16_385))),
        ("text", json!("secret\u{202e}")),
        ("text", json!("sk-proj-hidden")),
        ("text", json!("lease-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")),
        ("sessionId", json!("bad")),
        ("sessionId", json!(TURN.to_ascii_uppercase())),
        ("tools", json!([])),
        ("systemInstruction", json!("private")),
        ("maxOutputTokens", json!(1)),
        ("parts", json!([])),
        ("stream", json!(true)),
    ] {
        let mut input = message();
        input[field] = value;
        assert!(projected(input).is_err(), "{field}");
    }
    let raw = message()
        .to_string()
        .replace("\"text\":", "\"text\":\"a\",\"text\":");
    assert!(api::project(&parse(config()).unwrap(), raw.as_bytes()).is_err());
}

#[test]
fn r601_response_requires_one_complete_candidate_and_no_hidden_content_or_key() {
    let m = parse(config()).unwrap();
    let view = |v: &Value| api::response(v.to_string().as_bytes(), &m, KEY);
    let mut data = sample();
    assert_eq!(view(&data).unwrap().0.as_str(), TEXT);
    data["candidates"][0]["content"]["parts"] = json!([{"text":"part "},{"text":"two"}]);
    assert_eq!(view(&data).unwrap().0.as_str(), "part two");
    for (path, value) in [
        ("/modelVersion", json!("gemini-other")),
        ("/responseId", json!("")),
        ("/candidates/0/index", json!(1)),
        ("/candidates/0/finishReason", json!("MAX_TOKENS")),
        (
            "/candidates/0/content/parts",
            json!([{"text":"x","thought":true}]),
        ),
        (
            "/candidates/0/content/parts",
            json!([{"text":"x","functionCall":{}}]),
        ),
        (
            "/candidates/0/content/parts",
            json!([{"text":"disposable-"},{"text":"example-credential"}]),
        ),
        (
            "/candidates/0/content/parts/0/text",
            json!("a".repeat(32 * 1024 + 1)),
        ),
        ("/candidates/0/content/parts/0/text", json!("bidi\u{202e}")),
        ("/candidates/0/content/role", json!("user")),
        ("/candidates/0/safetyRatings/0/blocked", json!(true)),
        ("/candidates", json!([])),
        (
            "/candidates",
            json!([data["candidates"][0], data["candidates"][0]]),
        ),
    ] {
        let mut input = data.clone();
        *input.pointer_mut(path).unwrap() = value;
        assert!(view(&input).is_err(), "{path}");
    }
    data["promptFeedback"] = json!({"blockReason":"SAFETY"});
    assert!(view(&data).is_err());
}

#[test]
fn r601_counts_reject_ambiguous_modalities_mismatched_totals_and_arithmetic_overflow() {
    let m = parse(config()).unwrap();
    for (field, value) in [
        ("totalTokenCount", json!(21)),
        ("cachedContentTokenCount", json!(18)),
        ("thoughtsTokenCount", json!(u32::MAX)),
        ("candidatesTokenCount", json!(0)),
        ("promptTokenCount", json!(0)),
        ("candidatesTokenCount", json!(4.2)),
        ("toolUsePromptTokenCount", json!(1)),
        (
            "promptTokensDetails",
            json!([{"modality":"IMAGE","tokenCount":17}]),
        ),
        (
            "cacheTokensDetails",
            json!([{"modality":"TEXT","tokenCount":2}]),
        ),
        (
            "candidatesTokensDetails",
            json!([{"modality":"TEXT","tokenCount":9}]),
        ),
    ] {
        let mut v = sample();
        v["usageMetadata"][field] = value;
        assert!(
            api::response(v.to_string().as_bytes(), &m, KEY).is_err(),
            "{field}"
        );
    }
    let raw = sample().to_string().replace(
        "\"promptTokenCount\":",
        "\"promptTokenCount\":17,\"promptTokenCount\":",
    );
    assert!(api::response(raw.as_bytes(), &m, KEY).is_err());
    let mut v = sample();
    v["usageMetadata"] = json!({"promptTokenCount":1,"candidatesTokenCount":256,
        "thoughtsTokenCount":1,"totalTokenCount":258});
    assert!(api::response(v.to_string().as_bytes(), &m, KEY).is_err());
}

pub(super) fn connect(f: &Fixture, sid: &str) {
    let state = &f.state;
    f.owner.commit(|s|{
        let now=now_ms();
        let provider = state.manifest.provider();
        let login=accounts::login_for(s,f.root.path(),provider,Some(&state.dispatch),now)?.unwrap();
        s.bind_billing_identity(&state.dispatch,provider,sid,Some(&login.identity),now)?;
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
                 workspace_identity,context_generation,submission,resume_strategy,foreground_state,liveness,updated_at)
               VALUES('sess-'||?1,?1,?4,'live','default',?2,'worktree',1,'accepted',
                 'resume_or_resident','running','live',?3)",params![state.dispatch,sid,now,provider]).unwrap();
        Ok(())
    }).unwrap();
}

async fn bound() -> Fixture {
    let f = fixture_for(&std::env::current_exe().unwrap(), None, config())
        .await
        .0;
    assert!(f.state.current().is_err(), "no verified local session");
    connect(&f, TURN);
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

pub(super) fn report(view: &Value, accepted: bool) -> Value {
    json!({"operationId":view["operationId"],"taskId":view["taskId"],"review":view["review"],
        "revision":view["revision"],"accepted":accepted,"confirmed":true})
}

pub(super) fn finish(f: &Fixture, window: &str, report: Value) -> Result<Value> {
    execute(
        &f.owner,
        window,
        f.state.epoch,
        serde_json::from_value(json!({
            "generation":"g","dispatchId":f.state.dispatch,"report":report
        }))
        .unwrap(),
    )
}

pub(super) fn idle(f: &Fixture) {
    f.owner
        .commit(|s| {
            let now = now_ms();
            s.record_reservation_turn_link(&f.state.dispatch, "turn-1", Some("acp-3"), None, now)?;
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE sessions SET foreground_state='idle' WHERE dispatch_id=?1",
                        [&f.state.dispatch]
                    )
                    .unwrap(),
                1
            );
            assert!(!s.on_provider_idle(&f.state.dispatch, now)?.0);
            Ok(())
        })
        .unwrap();
}

async fn accept(f: &Fixture) -> (review::Registration, access::Receipt) {
    let (registration, rx) =
        review::request(f.state.clone(), projected(message()).unwrap()).unwrap();
    assert!(f.call("floating", Value::Null).is_err());
    let view = f.call("main", Value::Null).unwrap();
    let body: Value = serde_json::from_str(view["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["contents"][0]["parts"][0]["text"], "review");
    assert_eq!(view["responseStream"], false);
    assert_eq!(view["ceiling"]["totalNanoUsd"], "20");
    assert_eq!(view["provider"], GOOGLE);
    assert!(!view.to_string().contains(TURN));
    assert!(!view.to_string().contains(KEY));
    let decision = f.approve(&view);
    assert_eq!(
        f.call("main", decision.clone()).unwrap()["status"],
        "accepted"
    );
    assert!(f.call("main", decision).is_err());
    let permit = rx.await.unwrap();
    let receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    (registration, receipt)
}

async fn deliver(f: &Fixture) {
    let (registration, mut receipt) = accept(f).await;
    let (answer, counters) =
        api::response(sample().to_string().as_bytes(), &f.state.manifest, KEY).unwrap();
    receipt.attach(counters).unwrap();
    assert!(review::save_gemini(&registration.challenge, answer.clone()).is_err());
    receipt.finalize("confirmed").unwrap();
    review::save_gemini(&registration.challenge, answer.clone()).unwrap();
    assert!(review::save_gemini(&registration.challenge, answer).is_err());
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "sending");
    drop(registration);
    let waiting = f.call("main", Value::Null).unwrap();
    assert_eq!(waiting["status"], "awaitingGeminiIdle");
    assert!(waiting.get("text").is_none());
    assert!(review::request(f.state.clone(), projected(message()).unwrap()).is_err());
}

#[tokio::test]
async fn r601_signed_session_must_match_original_objective_and_bound_local_turn() {
    let f = bound().await;
    for (field, value) in [
        ("text", json!("internal launch instructions")),
        ("sessionId", json!(uuid::Uuid::new_v4().to_string())),
    ] {
        let mut body = message();
        body[field] = value;
        assert!(
            review::request(f.state.clone(), projected(body).unwrap()).is_err(),
            "{field}"
        );
    }
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let (_reg, _rx) = review::request(f.state.clone(), projected(message()).unwrap()).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    let operation = f.approve(&view);
    let db = f.owner.store_guard().unwrap();
    db.conn
        .execute("UPDATE runs SET objective='other'", [])
        .unwrap();
    drop(db);
    assert!(f.call("main", operation).is_err());
    assert!(f.call("main", Value::Null).is_err());
}

#[tokio::test]
async fn r601_only_the_original_owner_can_finish_once_after_the_ack_and_idle() {
    for accepted in [true, false] {
        let f = bound().await;
        deliver(&f).await;
        idle(&f);
        let view = f.call("main", Value::Null).unwrap();
        assert_eq!(view["status"], "geminiResult");
        assert_eq!(view["text"], TEXT);
        assert_eq!(view["provider"], GOOGLE);
        for hidden in ["private-native-id", "internal", TURN, KEY, "broker-alpha"] {
            assert!(!view.to_string().contains(hidden));
        }
        let ok = report(&view, accepted);
        assert!(finish(&f, "detached", ok.clone()).is_err());
        for (field, value) in [
            ("revision", json!("0")),
            ("taskId", json!("foreign")),
            ("operationId", json!("other")),
            ("review", json!("expired")),
            ("confirmed", json!(false)),
        ] {
            let mut invalid = ok.clone();
            invalid[field] = value;
            assert!(finish(&f, "main", invalid).is_err(), "{field}");
        }
        let result = finish(&f, "main", ok.clone()).unwrap();
        assert_eq!(result["status"], "reportAccepted");
        assert_eq!(
            result["outcome"],
            if accepted { "succeeded" } else { "failed" }
        );
        for name in [
            "dispatchId",
            "generation",
            "taskId",
            "operationId",
            "review",
        ] {
            assert_eq!(result[name], view[name]);
        }
        assert!(finish(&f, "main", ok).is_err());
        assert_eq!(f.call("main", Value::Null).unwrap()["status"], "confirmed");
        let s = f.owner.store_guard().unwrap();
        let (state, refs): (String, String) = s
            .conn
            .query_row(
                "SELECT state,evidence_refs_json FROM dispatches WHERE id=?1",
                [&f.state.dispatch],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "stopping");
        assert!(refs.contains(view["operationId"].as_str().unwrap()));
        assert!(!refs.contains(TEXT));
        let n: u32 = s
            .conn
            .query_row(
                "SELECT count(*) FROM events WHERE event_type='model.gemini_reviewed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }
}

#[tokio::test]
async fn r601_unknown_answer_preserves_the_hold_and_cannot_release_a_reply_or_repeat() {
    let f = bound().await;
    let (reg, receipt) = accept(&f).await;
    drop(receipt);
    let (answer, _) =
        api::response(sample().to_string().as_bytes(), &f.state.manifest, KEY).unwrap();
    assert!(review::save_gemini(&reg.challenge, answer).is_err());
    drop(reg);
    let status = f.call("main", Value::Null).unwrap();
    assert_eq!(status["status"], "unknown");
    assert!(status.get("text").is_none());
    assert!(review::request(f.state.clone(), projected(message()).unwrap()).is_err());
    let store = f.owner.store_guard().unwrap();
    let count: u32 = store
        .conn
        .query_row(
            "SELECT count(*) FROM budget_reservations WHERE dispatch_id=?1 AND state='reserved'",
            [&f.state.dispatch],
            |r| r.get(0),
        )
        .unwrap();
    assert!(count > 0);
}

#[tokio::test]
async fn r601_verified_counts_do_not_duplicate_thought_tokens_or_move_money() {
    let f = bound().await;
    let page = || delivery_tests::account_page(&f, "main").unwrap()["items"][0].clone();
    let before = page();
    deliver(&f).await;
    let after = page();
    assert_eq!(
        after["gatewayUsage"],
        json!({"requests":1,"measured":1,"inputTokens":17,
        "outputTokens":9,"cacheRead":3,"cacheWrite":null,"reasoning":5})
    );
    for field in [
        "scopes",
        "heldScopes",
        "settledNano",
        "maxHoldNano",
        "records",
        "invoice",
        "status",
    ] {
        assert_eq!(before[field], after[field], "{field}");
    }
    for hidden in [TEXT, "private-native-id", TURN, KEY] {
        assert!(!after.to_string().contains(hidden));
    }
    let db = f.owner.store_guard().unwrap();
    for table in ["model_response_usage", "usage_records"] {
        assert_eq!(
            db.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                    .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }
    for sql in [
        "UPDATE gemini_response_usage SET input_tokens=5",
        "DELETE FROM gemini_response_usage",
        "INSERT OR REPLACE INTO gemini_response_usage SELECT * FROM gemini_response_usage LIMIT 1",
    ] {
        assert!(db.conn.execute(sql, []).is_err(), "{sql}");
    }
    // A signed login and an identical preset label cannot substitute for
    // the separate approval that made this a Gemini API dispatch.
    assert_eq!(
        db.conn
            .execute(
                "DELETE FROM settings WHERE key='model.plan.v1.'||?1",
                [&f.state.task],
            )
            .unwrap(),
        1
    );
    drop(db);
    assert!(delivery_tests::account_page(&f, "main").is_err());
}

#[tokio::test]
async fn r601_any_revocation_or_change_to_the_original_delivery_blocks_review() {
    for change in [
        "vault", "revision", "session", "link", "grant", "outcome", "process", "slot",
    ] {
        let f = bound().await;
        deliver(&f).await;
        idle(&f);
        let view = f.call("main", Value::Null).unwrap();
        assert_eq!(view["text"], TEXT);
        let decision = report(&view, true);
        match change {
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "process" => f.state.stop.cancel(),
            "grant" => {
                assert!(
                    f.owner
                        .leases
                        .revoke_for_dispatch_epoch(&f.state.dispatch, &f.state.run, 1)
                        > 0
                );
            }
            other => {
                let sql = match other {
                    "revision" => "UPDATE tasks SET revision=revision+1",
                    "session" => "UPDATE sessions SET native_session_ref='other'",
                    "link" => "UPDATE reservation_turn_links SET native_turn_id='acp-4'",
                    "outcome" => "UPDATE effects SET state='unknown' WHERE kind='model.request'",
                    "slot" => "UPDATE dispatches SET slot_held=1",
                    _ => unreachable!(),
                };
                assert_eq!(
                    f.owner
                        .store_guard()
                        .unwrap()
                        .conn
                        .execute(sql, [])
                        .unwrap(),
                    1
                );
            }
        }
        assert!(f.call("main", Value::Null).is_err(), "{change}");
        assert!(finish(&f, "main", decision).is_err(), "{change}");
    }
}

#[tokio::test]
async fn r601_failed_audit_keeps_the_reply_and_does_not_commit_an_outcome() {
    let f = bound().await;
    deliver(&f).await;
    idle(&f);
    let view = f.call("main", Value::Null).unwrap();
    let decision = report(&view, true);
    f.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER reject_review BEFORE INSERT ON events WHEN NEW.event_type='model.gemini_reviewed'
            BEGIN SELECT RAISE(ABORT,'fixture'); END;"
    ).unwrap();
    assert!(finish(&f, "main", decision.clone()).is_err());
    assert_eq!(f.call("main", Value::Null).unwrap(), view);
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER reject_review")
        .unwrap();
    assert_eq!(
        finish(&f, "main", decision).unwrap()["status"],
        "reportAccepted"
    );
}

#[tokio::test]
async fn r601_same_preset_does_not_confuse_general_acp_and_signed_google_budgets() {
    let f = bound().await;
    let store = f.owner.store_guard().unwrap();
    let agent = f.state.manifest.agent();
    let check = |run: Option<&str>| {
        store
            .matching_budget_scopes(run, agent, "local", None)
            .unwrap()
            .into_iter()
            .filter(|scope| scope.starts_with("source:"))
            .collect::<Vec<_>>()
    };
    assert_eq!(check(Some(&f.state.run)), ["source:google-gemini"]);
    assert_eq!(check(None), ["source:acp"]);
    assert_eq!(check(Some("other")), ["source:acp"]);
    let scopes:Vec<String>=store.conn.prepare(
        "SELECT scope_key FROM budget_reservations WHERE dispatch_id=?1 AND scope_key LIKE 'source:%' AND state='reserved'")
        .unwrap().query_map([&f.state.dispatch], |r|r.get(0)).unwrap()
        .collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(scopes, ["source:google-gemini"]);
    assert!(
        store
            .reviewed_gemini(None, Some(&f.state.dispatch))
            .unwrap()
    );
    assert!(
        !store
            .reviewed_gemini(Some("other"), Some(&f.state.dispatch))
            .unwrap()
    );
    assert!(
        store
            .verify_resident_login(GOOGLE, &f.state.dispatch, 1, None, now_ms())
            .is_err()
    );
    assert!(
        provider_home::login_identity(f.root.path(), GOOGLE, None, now_ms())
            .unwrap()
            .is_none()
    );
    assert!(
        provider_home::login_identity(f.root.path(), GOOGLE, Some("regular"), now_ms()).is_err()
    );
    assert!(
        accounts::login_for(
            &store,
            f.root.path(),
            "acp",
            Some(&f.state.dispatch),
            now_ms()
        )
        .is_err()
    );
}

#[tokio::test]
async fn r601_google_throttle_is_an_independent_hold_without_an_automatic_retry() {
    let f = bound().await;
    let (registration, mut receipt) = accept(&f).await;
    let mut headers = HeaderMap::new();
    headers.insert("retry-after", HeaderValue::from_static("90"));
    headers.insert("retry-after-ms", HeaderValue::from_static("1"));
    relay::gemini_limit(&mut receipt, &headers).unwrap();
    drop(registration);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "failed");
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
    assert_eq!(limit["cause"], "unknown");
    assert_eq!(
        limit["retryAtMs"].as_i64().unwrap() - limit["observedAtMs"].as_i64().unwrap(),
        90_000
    );
    assert!(review::request(f.state.clone(), projected(message()).unwrap()).is_err());
    assert_eq!(
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT count(*) FROM effects WHERE kind='model.request'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
        1
    );
}
