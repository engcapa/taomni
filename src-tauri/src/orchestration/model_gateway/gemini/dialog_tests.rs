//! Original and new effects have distinct real ledger identities. Use
//! synthetic signed account data and responses. Do not start an actor.
use super::*;

#[path = "question_only_tests.rs"]
pub(in crate::orchestration::model_gateway::tests) mod question_only_tests;

const QUESTION: &str = "Explain the final public point in one sentence.";
const NEW_SESSION: &str = "280baf7a-b321-46ff-88cc-fab678789bbb";

fn signed(stream: bool) -> Value {
    let mut doc = config();
    doc["protocol"] = json!(if stream {
        "taomni.gemini.dialog.stream.v1"
    } else {
        "taomni.gemini.dialog.v1"
    });
    doc
}

async fn original() -> (Fixture, Value) {
    let f = fixture_for(&std::env::current_exe().unwrap(), None, signed(false))
        .await
        .0;
    connect(&f, TURN);
    deliver(&f).await;
    idle(&f);
    let result = f.call("main", Value::Null).unwrap();
    assert_eq!(result["dialog"]["prompt"], "review");
    assert_eq!(result["dialog"]["limitNano"], "20");
    assert_ne!(result["review"], result["dialog"]["review"]);
    (f, result)
}

fn propose(view: &Value) -> Value {
    let mut decision = report(view, true);
    decision["next"] = json!({
        "review":view["dialog"]["review"],"limitNano":"20","question":QUESTION,
        "sharePair":true,"approveLimit":true,"createPlan":true
    });
    decision
}

fn stage(f: &Fixture, view: &Value) -> Value {
    let input = propose(view);
    let result = finish(f, "main", input.clone()).unwrap();
    assert_eq!(result["outcome"], "succeeded");
    assert!(finish(f, "main", input).is_err());
    let next = result["next"].clone();
    assert_eq!(next["status"], "planned");
    assert_eq!(next["expiresAtMs"], view["expiresAtMs"]);
    assert_eq!(next["limitNano"], "20");
    assert_eq!(next["review"], view["dialog"]["review"]);
    assert_ne!(next["taskId"], view["taskId"]);
    assert_ne!(next["runId"], f.state.run);
    assert_eq!(next["question"], QUESTION);
    let s = f.owner.store_guard().unwrap();
    let raw: String = s
        .conn
        .query_row(
            "SELECT spec_json FROM tasks WHERE id=?1 AND active_dispatch_id IS NULL
         AND requested_scope_json='[\"worktree:read\",\"model.request\"]'",
            [next["taskId"].as_str().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    let spec: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(spec["planOnly"], true);
    assert_eq!(spec["turnMode"], "strict");
    assert_eq!(spec["estimatedTurnNano"], "20");
    assert_eq!(spec["geminiContext"], next["contextReview"]);
    assert!(!raw.contains(TEXT));
    assert!(!next.to_string().contains(TEXT));
    let count: i64 = s
        .conn
        .query_row(
            "SELECT (SELECT count(*) FROM settings WHERE instr(value_json,?1))
          +(SELECT count(*) FROM audit_log WHERE instr(result,?1))
          +(SELECT count(*) FROM runs WHERE instr(objective,?1))
          +(SELECT count(*) FROM tasks WHERE instr(spec_json,?1))",
            [TEXT],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    next
}

fn approve_next(f: &Fixture, plan: &Value) {
    f.owner
        .commit(|s| {
            let scope = vec!["worktree:read".into(), "model.request".into()];
            let (n, _) = s.approve_or_cancel_plan(
                plan["runId"].as_str().unwrap(),
                "desktop-human",
                "approve",
                Some("fixture"),
                Some("main"),
                Some(&scope),
                now_ms(),
            )?;
            assert_eq!(n, 1);
            Ok(())
        })
        .unwrap();
}

async fn launch_next(f: &mut Fixture, next: &Value) {
    assert!(install(f, next, None).await.is_none());
    connect(f, NEW_SESSION);
}

pub(in crate::orchestration::model_gateway::tests) async fn hosted(
    f: &mut Fixture,
    cli: &Path,
) -> (Plan, &'static str, &'static str) {
    connect(f, TURN);
    deliver(f).await;
    idle(f);
    let result = f.call("main", Value::Null).unwrap();
    let next = stage(f, &result);
    (install(f, &next, Some(cli)).await.unwrap(), QUESTION, TEXT)
}

async fn install(f: &mut Fixture, next: &Value, cli: Option<&Path>) -> Option<Plan> {
    approve_next(f, next);
    let (claim, pin) = f
        .owner
        .commit(|s| {
            let now = now_ms();
            let (claim, pin) =
                billing_admission::claim(s, true, now)?.expect("separate planned request");
            s.mark_dispatch_active(&claim.dispatch_id, now)?;
            Ok((claim, pin))
        })
        .unwrap();
    assert_eq!(claim.task_id, next["taskId"]);
    let dispatch = claim.dispatch_id;
    let profile = f.root.path();
    let lease = f
        .owner
        .leases
        .issue(
            "worker",
            PrincipalRole::Worker,
            "g",
            f.owner.instance_id(),
            Some(claim.run_id.clone()),
            Some(dispatch.clone()),
            1,
            "cli",
            now_ms(),
        )
        .unwrap();
    let file = write_private_lease_file(profile, &dispatch, &lease.token).unwrap();
    let executable = std::env::current_exe().unwrap();
    let program = cli.unwrap_or(&executable);
    let prepared = billing_admission::launch(pin, async {
        let prepared = cli.map(|binary| {
            plan(
                profile,
                &dispatch,
                GOOGLE,
                program,
                Some(binary),
                &profile.join("source"),
                true,
            )
            .unwrap()
            .unwrap()
        });
        provider_home::prepare(&provider_home::HomeContext {
            profile,
            dispatch: &dispatch,
            provider: GOOGLE,
            generation: "g",
            program: &program,
            worktree: profile,
            read_only: true,
            network: false,
            resume: false,
        })
        .unwrap();
        prepared
    })
    .await;
    f.state = Arc::new(Bound {
        service: Arc::downgrade(&f.owner),
        epoch: f.owner.vault_epoch(),
        run: claim.run_id,
        task: claim.task_id,
        dispatch,
        lease: file,
        manifest: f.state.manifest.clone(),
        stop: f.owner.model_reviews.child().unwrap(),
    });
    prepared
}

fn prompt(f: &Fixture, question: &str) -> contract::Projection {
    let body =
        json!({"model":EXAMPLE,"maxOutputTokens":256,"sessionId":NEW_SESSION,"text":question});
    api::project(&f.state.manifest, body.to_string().as_bytes()).unwrap()
}

#[test]
fn r901_dialog_is_a_separate_issuer_decision_with_one_bounded_call_per_plan() {
    for stream in [false, true] {
        let original = signed(stream);
        let accepted = parse(original.clone()).unwrap();
        assert!(accepted.dialog() && accepted.gemini());
        assert_eq!(accepted.gemini_stream(), stream);
        let mut prior = config();
        if stream {
            prior["protocol"] = json!("taomni.gemini.stream.v1");
        }
        let prior = parse(prior).unwrap();
        assert_eq!(prior.endpoint(), accepted.endpoint());
        assert_ne!(prior.rotation_scope(), accepted.rotation_scope());
        for price in [
            json!("0"),
            Value::Null,
            json!("01"),
            json!("1.0"),
            json!("1".repeat(19)),
        ] {
            let mut bad = original.clone();
            bad["allInRequestNanoUsd"] = price;
            assert!(parse(bad).is_err());
        }
        let mut multiple = original;
        multiple["maxRequests"] = json!(2);
        assert!(parse(multiple).is_err());
    }
}

#[tokio::test]
async fn r901_separate_plan_and_one_new_approval_are_required_before_projecting_the_original_pair()
{
    let (mut f, view) = original().await;
    let next = stage(&f, &view);
    assert!(
        f.owner
            .commit(|s| billing_admission::claim(s, true, now_ms()))
            .unwrap()
            .is_none()
    );
    launch_next(&mut f, &next).await;
    assert!(review::request(f.state.clone(), prompt(&f, "not approved")).is_err());
    let local = prompt(&f, QUESTION);
    assert!(!local.body.contains(TEXT));
    let (registration, rx) = review::request(f.state.clone(), local).unwrap();
    let ticket = f.call("main", Value::Null).unwrap();
    assert_eq!(ticket["contextReview"], next["contextReview"]);
    assert_eq!(ticket["ceiling"]["requests"], 1);
    let body: Value = serde_json::from_str(ticket["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        body["contents"],
        json!([
            {"role":"user","parts":[{"text":"review"}]},
            {"role":"model","parts":[{"text":TEXT}]},
            {"role":"user","parts":[{"text":QUESTION}]}
        ])
    );
    assert!(!ticket.to_string().contains(TURN));
    assert!(!ticket.to_string().contains("thoughtSignature"));
    assert_eq!(
        f.call("main", f.approve(&ticket)).unwrap()["status"],
        "accepted"
    );
    let permit = rx.await.unwrap();
    let mut receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    let mut data = sample();
    data["responseId"] = json!("another-private-id");
    data["candidates"][0]["content"]["parts"][0]["text"] = json!("Answer to the separate question");
    let (answer, reading) =
        api::response(data.to_string().as_bytes(), &f.state.manifest, KEY).unwrap();
    receipt.attach(reading).unwrap();
    receipt.finalize("confirmed").unwrap();
    review::save_gemini(&registration.challenge, answer).unwrap();
    drop(registration);
    idle(&f);
    let result = f.call("main", Value::Null).unwrap();
    assert_eq!(result["text"], "Answer to the separate question");
    assert!(result.get("dialog").is_none());
    // A missing ticket must be rejected on the IPC boundary. Also reach
    // the service with a well-formed replay of the first turn's real ticket.
    let mut replay = propose(&result);
    assert!(replay["next"]["review"].is_null());
    assert!(
        serde_json::from_value::<review::Decision>(json!({
            "generation":"g","dispatchId":f.state.dispatch,"report":replay
        }))
        .is_err()
    );
    replay["next"]["review"] = view["dialog"]["review"].clone();
    assert!(replay["next"]["review"].is_string());
    assert!(finish(&f, "main", replay).is_err());
    assert_eq!(f.call("main", Value::Null).unwrap(), result);
    assert_eq!(
        finish(&f, "main", report(&result, true)).unwrap()["outcome"],
        "succeeded"
    );
    let distinct: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(DISTINCT dispatch_id) FROM gemini_response_usage",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(distinct, 2);
}

#[tokio::test]
async fn r901_an_ordinary_result_cannot_authorize_context_and_a_rejected_report_cannot_create_a_plan()
 {
    let f = bound().await;
    deliver(&f).await;
    idle(&f);
    let mut value = f.call("main", Value::Null).unwrap();
    assert!(value.get("dialog").is_none());
    value["dialog"] = json!({"review":"d".repeat(64)});
    assert!(finish(&f, "main", propose(&value)).is_err());
    assert_eq!(
        finish(&f, "main", report(&value, false)).unwrap()["outcome"],
        "failed"
    );
}

#[tokio::test]
async fn r901_changed_cost_context_private_questions_and_non_original_windows_are_denied_before_reporting()
 {
    let (f, value) = original().await;
    let next = propose(&value);
    assert!(finish(&f, "other", next.clone()).is_err());
    let mut denied = next.clone();
    denied["accepted"] = json!(false);
    assert!(finish(&f, "main", denied).is_err());
    for (k, v) in [
        ("sharePair", json!(false)),
        ("createPlan", json!(false)),
        ("approveLimit", json!(false)),
        ("question", json!("token=private")),
        ("question", json!("x".repeat(4097))),
        ("question", json!(" abc ")),
        ("question", json!("abc\u{202e}def")),
        ("question", json!(TEXT)),
        ("limitNano", json!("21")),
        ("review", value["review"].clone()),
    ] {
        let mut changed = next.clone();
        changed["next"][k] = v;
        assert!(finish(&f, "main", changed).is_err(), "{k}");
    }
    assert_eq!(f.call("main", Value::Null).unwrap(), value);
    for invalid in [Value::Null, json!({"question":"unapproved"})] {
        let mut changed = next.clone();
        changed["next"] = invalid;
        assert!(
            serde_json::from_value::<review::Decision>(
                json!({"generation":"g","dispatchId":f.state.dispatch,"report":changed})
            )
            .is_err()
        );
    }
}

#[tokio::test]
async fn r901_new_private_context_or_run_budget_tampering_rolls_back_the_original_outcome() {
    let (f, value) = original().await;
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TRIGGER substitute_next AFTER INSERT ON audit_log
         WHEN NEW.policy='model.gemini.context.v1'
         BEGIN UPDATE budget_reservations SET limit_nano='21'
           WHERE state='policy' AND limit_nano='20' AND scope_key LIKE 'run:%'; END;",
        )
        .unwrap();
    assert!(finish(&f, "main", propose(&value)).is_err());
    assert_eq!(f.call("main", Value::Null).unwrap(), value);
    let store = f.owner.store_guard().unwrap();
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM runs", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        1
    );
    assert!(
        !store
            .gemini_contexts
            .values()
            .any(|c| c.upgrade().is_some())
    );
}

#[tokio::test]
async fn r901_expired_authority_lost_memory_or_changed_original_ledger_cannot_release_a_new_request()
 {
    for fault in ["missing", "vault", "evidence", "context", "limit"] {
        let (f, value) = original().await;
        let plan = stage(&f, &value);
        approve_next(&f, &plan);
        let task = plan["taskId"].as_str().unwrap();
        if fault == "vault" {
            f.owner.on_vault_locked(now_ms()).unwrap();
            f.owner.on_vault_unlocked();
        }
        let mut s = f.owner.store_guard().unwrap();
        assert!(
            super::super::super::check_gemini_plan(
                &s,
                task,
                true,
                plan["expiresAtMs"].as_i64().unwrap()
            )
            .is_err()
        );
        match fault{
            "missing"=>s.gemini_contexts.clear(),
            "vault"=>{},
            "evidence"=>s.conn.execute_batch("DELETE FROM audit_log WHERE policy='model.gemini.context.v1'").unwrap(),
            "context"=>s.conn.execute_batch("DELETE FROM settings WHERE key GLOB 'model.plan.v1.context.*'").unwrap(),
            "limit"=>s.conn.execute_batch("UPDATE budget_reservations SET limit_nano='21' WHERE state='policy' AND limit_nano='20' AND scope_key LIKE 'run:%'").unwrap(),
            _=>unreachable!()
        }
        assert!(
            super::super::super::check_gemini_plan(&s, task, true, now_ms()).is_err(),
            "{fault}"
        );
    }
}

#[tokio::test]
async fn r901_losing_a_verified_pair_at_the_last_confirmation_cannot_send_or_downgrade_the_body() {
    let (mut f, value) = original().await;
    let next = stage(&f, &value);
    launch_next(&mut f, &next).await;
    let (_registration, rx) = review::request(f.state.clone(), prompt(&f, QUESTION)).unwrap();
    let preview = f.call("main", Value::Null).unwrap();
    f.owner.store_guard().unwrap().gemini_contexts.clear();
    assert!(f.call("main", f.approve(&preview)).is_err());
    assert!(f.state.current().is_err());
    assert!(review::request(f.state.clone(), prompt(&f, QUESTION)).is_err());
    drop(rx);
}
