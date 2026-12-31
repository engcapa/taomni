//! The account switch uses the real owner-selection command with two
//! locally signed unit fixtures. No actor, network or API call is started.
use super::*;

#[path = "question_integrity_tests.rs"]
mod integrity;

fn target(f: &Fixture, next: &Value) -> Value {
    let sub = f.owner.subscribe("main").unwrap();
    assert!(
        sub.capabilities
            .iter()
            .any(|c| c == "model.geminiQuestionOnly")
    );
    let rev: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT revision FROM tasks WHERE id=?1",
            [next["taskId"].as_str().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    json!({
        "generation":"g","subscriptionId":sub.subscription_id,"runId":next["runId"],
        "taskId":next["taskId"],"revision":rev.to_string(),"followup":{"action":"review"}
    })
}

fn call(f: &Fixture, request: &Value) -> Result<Value> {
    execute(
        &f.owner,
        "main",
        f.state.epoch,
        serde_json::from_value(request.clone()).unwrap(),
    )
}

fn decision(f: &Fixture, original: &Value) -> Value {
    let v = call(f, original).unwrap();
    assert_eq!(v["status"], "paired");
    assert_eq!(v["question"], QUESTION);
    assert_eq!(v["previousQuestionBytes"], "review".len() as u64);
    assert_eq!(v["previousAnswerBytes"], TEXT.len() as u64);
    assert!(!v.to_string().contains(TEXT));
    let mut decision = original.clone();
    decision["followup"] = json!({"action":"replace","review":v["review"],"question":QUESTION,
        "limitNano":"20","cancelPreviousPlan":true,"discardPair":true,
        "approveNewLimit":true,"createNewPlan":true});
    decision
}

async fn prepared() -> (Fixture, Value, Value) {
    let (f, view) = original().await;
    let next = stage(&f, &view);
    let item = target(&f, &next);
    let submit = decision(&f, &item);
    (f, item, submit)
}

fn replace(f: &Fixture, request: &Value) -> Value {
    let result = call(f, request).unwrap();
    assert_eq!(result["status"], "replaced");
    assert_eq!(result["review"], request["followup"]["review"]);
    assert_eq!(result["previousCancelled"], true);
    assert_eq!(result["requiresApproval"], true);
    assert_eq!(result["sharesPair"], false);
    assert_eq!(result["question"], QUESTION);
    assert_eq!(result["limitNano"], "20");
    assert_ne!(result["nextRunId"], request["runId"]);
    assert_ne!(result["nextTaskId"], request["taskId"]);
    assert!(!result.to_string().contains(TEXT));
    json!({"runId":result["nextRunId"],"taskId":result["nextTaskId"],
        "revision":result["nextRevision"],"expiresAtMs":result["expiresAtMs"]})
}

fn approved(f: &Fixture, next: &Value) -> bool {
    f.owner
        .commit(|s| {
            s.approve_or_cancel_plan(
                next["runId"].as_str().unwrap(),
                "desktop-human",
                "approve",
                Some("fixture"),
                Some("main"),
                Some(&["worktree:read".into(), "model.request".into()]),
                now_ms(),
            )
        })
        .is_ok()
}

fn rotate_back(f: &Fixture) {
    let root = f
        .root
        .path()
        .join("provider-login/google-gemini/accounts/broker-beta");
    ensure_private_directory(&root).unwrap();
    let doc = signed(false).to_string();
    let p = json!({"identity":{"issuer":"fixture","keyId":"test","provider":GOOGLE,
        "account":"two","instance":"second","generation":1,"proofId":"proof-two"},
        "credentialSha256":contract::digest(doc.as_bytes()),"validFromMs":0,"validUntilMs":i64::MAX
    })
    .to_string();
    let sig = SigningKey::from_bytes(&[31; 32]).sign(&[IDENTITY_DOMAIN, p.as_bytes()].concat());
    write_private_file(&root.join("credential.json"), doc.as_bytes()).unwrap();
    write_private_file(
        &root.join("credential.proof.json"),
        json!({"payload":p,"signatureHex":hex::encode(sig.to_bytes())})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let execute = |value: Value| {
        accounts::execute(
            &f.owner,
            "main",
            f.state.epoch,
            serde_json::from_value(value).unwrap(),
        )
        .unwrap()
    };
    let read = || execute(json!({"generation":"g","provider":GOOGLE}));
    let items = read();
    let slots = items["items"].as_array().unwrap();
    assert_eq!(slots.len(), 2, "{items}");
    let a = slots.iter().find(|item| item["active"] == true).unwrap();
    let b = slots.iter().find(|item| item["active"] == false).unwrap();
    for slot in [b, a] {
        execute(json!({"generation":"g","provider":GOOGLE,"activate":{
            "slotRef":slot["slotRef"],"confirmed":true,"review":read()["review"]}}));
        assert!(
            read()["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["active"] == true && v["slotRef"] == slot["slotRef"])
        );
    }
}

#[tokio::test]
async fn r1216_returning_to_the_same_signed_login_invalidates_first_offer_not_its_owned_result() {
    let (f, view) = original().await;
    rotate_back(&f);
    assert!(finish(&f, "main", propose(&view)).is_err());
    let now = f.call("main", Value::Null).unwrap();
    assert!(now.get("dialog").is_none());
    assert_eq!(now["text"], TEXT);
    assert_eq!(
        finish(&f, "main", report(&now, true)).unwrap()["outcome"],
        "succeeded"
    );
}

#[tokio::test]
async fn r1216_returning_to_the_same_choice_cannot_revive_previews_or_authorize_either_draft() {
    for single in [false, true] {
        let (f, item, confirmation) = prepared().await;
        let plan = if single {
            replace(&f, &confirmation)
        } else {
            item
        };
        let latest = target(&f, &plan);
        assert!(call(&f, &latest).is_ok());
        rotate_back(&f);
        assert!(call(&f, &latest).is_err());
        assert!(call(&f, &confirmation).is_err());
        assert!(!approved(&f, &plan));
    }
}

#[tokio::test]
async fn r1216_returning_to_prior_login_after_approval_never_claims_a_followup() {
    let (f, _, confirmation) = prepared().await;
    let plan = replace(&f, &confirmation);
    approve_next(&f, &plan);
    rotate_back(&f);
    let claimed = f
        .owner
        .commit(|s| billing_admission::claim(s, true, now_ms()));
    assert!(!matches!(claimed, Ok(Some(_))));
    let store = f.owner.store_guard().unwrap();
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT count(*) FROM dispatches WHERE task_id=?1",
                [plan["taskId"].as_str().unwrap()],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn r1216_swapping_the_choice_after_dispatch_cannot_release_an_old_egress_decision() {
    for reduced in [false, true] {
        let (mut f, item, confirm) = prepared().await;
        let plan = if reduced { replace(&f, &confirm) } else { item };
        launch_next(&mut f, &plan).await;
        let (_registration, _rx) = review::request(f.state.clone(), prompt(&f, QUESTION)).unwrap();
        let ticket = f.call("main", Value::Null).unwrap();
        rotate_back(&f);
        assert!(f.call("main", f.approve(&ticket)).is_err());
        assert!(f.state.current().is_err());
    }
}

#[tokio::test]
async fn r1216_question_only_cancels_the_unapproved_plan_preserves_evidence_and_requires_fresh_funding()
 {
    let (f, item, confirm) = prepared().await;
    let previous = call(&f, &item).unwrap();
    let plan = replace(&f, &confirm);
    assert!(call(&f, &confirm).is_err());
    assert!(call(&f, &item).is_err());
    assert!(!approved(&f, &item));
    let single = call(&f, &target(&f, &plan)).unwrap();
    assert_eq!(single["status"], "questionOnly");
    assert_eq!(single["previousTaskId"], item["taskId"]);
    assert_eq!(single["previousRunId"], item["runId"]);
    assert_eq!(single["question"], QUESTION);
    assert_eq!(single["expiresAtMs"], previous["expiresAtMs"]);
    assert!(single.get("review").is_none());
    assert!(!single.to_string().contains(TEXT));
    let s = f.owner.store_guard().unwrap();
    let old = item["taskId"].as_str().unwrap();
    let new = plan["taskId"].as_str().unwrap();
    assert!(!s.approved_model_plan(new).unwrap());
    let proof: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks a JOIN tasks b ON a.run_id!=b.run_id
            JOIN runs old ON old.id=a.run_id JOIN runs fresh ON fresh.id=b.run_id
            JOIN budget_reservations p ON p.scope_key='run:'||old.id AND p.state='policy'
            JOIN budget_reservations q ON q.scope_key='run:'||fresh.id AND q.state='policy'
            WHERE a.id=?1 AND b.id=?2 AND a.state='cancelled' AND b.state='ready'
              AND a.failure_reason='PLAN_CANCELLED_UNAPPROVED' AND old.state='settled'
              AND fresh.state='active' AND old.objective=?3 AND fresh.objective=?3
              AND json_type(b.spec_json,'$.planOnly')='true' AND q.limit_nano='20'
              AND p.limit_nano='20' AND q.reserved_nano='0' AND q.settled_nano='0'
              AND json_extract(b.spec_json,'$.turnMode')='strict')
              AND (SELECT count(*) FROM effects WHERE kind='model.request')=1
              AND (SELECT count(*) FROM gemini_response_usage)=1
              AND NOT EXISTS(SELECT 1 FROM dispatches WHERE task_id IN (?1,?2))
              AND NOT EXISTS(SELECT 1 FROM settings WHERE instr(value_json,?4))
              AND NOT EXISTS(SELECT 1 FROM audit_log WHERE instr(result,?4))
              AND NOT EXISTS(SELECT 1 FROM tasks WHERE instr(spec_json,?4))",
            params![old, new, QUESTION, TEXT],
            |r| r.get(0),
        )
        .unwrap();
    assert!(proof);
}

#[tokio::test]
async fn r1216_the_new_prompt_carries_just_one_question_and_reaches_an_independent_metered_answer()
{
    let (mut f, _, confirm) = prepared().await;
    let plan = replace(&f, &confirm);
    launch_next(&mut f, &plan).await;
    assert!(review::request(f.state.clone(), prompt(&f, TEXT)).is_err());
    let (registration, rx) = review::request(f.state.clone(), prompt(&f, QUESTION)).unwrap();
    let ticket = f.call("main", Value::Null).unwrap();
    assert!(ticket.get("contextReview").is_none());
    assert_eq!(
        ticket["body"],
        api::canonical(&f.state.manifest, QUESTION).unwrap()
    );
    assert!(!ticket.to_string().contains(TEXT));
    assert_eq!(
        f.call("main", f.approve(&ticket)).unwrap()["status"],
        "accepted"
    );
    let permit = rx.await.unwrap();
    let mut receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
    let mut sample = sample();
    sample["responseId"] = json!("separate-second-answer");
    sample["candidates"][0]["content"]["parts"][0]["text"] = json!("Only the current question");
    let (answer, usage) =
        api::response(sample.to_string().as_bytes(), &f.state.manifest, KEY).unwrap();
    receipt.attach(usage).unwrap();
    receipt.finalize("confirmed").unwrap();
    review::save_gemini(&registration.challenge, answer).unwrap();
    drop(registration);
    idle(&f);
    let view = f.call("main", Value::Null).unwrap();
    assert_eq!(view["text"], "Only the current question");
    assert!(view.get("dialog").is_none());
    assert_eq!(
        finish(&f, "main", report(&view, true)).unwrap()["outcome"],
        "succeeded"
    );
    let count: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(DISTINCT dispatch_id) FROM gemini_response_usage",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn r1216_old_review_cannot_replace_an_already_approved_or_dispatched_plan() {
    for launched in [false, true] {
        let (mut f, plan, decision) = prepared().await;
        if launched {
            launch_next(&mut f, &plan).await
        } else {
            approve_next(&f, &plan)
        }
        assert!(call(&f, &decision).is_err());
        assert!(call(&f, &plan).is_err());
        if launched {
            let (_registration, _rx) =
                review::request(f.state.clone(), prompt(&f, QUESTION)).unwrap();
            let ticket = f.call("main", Value::Null).unwrap();
            assert!(ticket["contextReview"].is_string());
            assert!(ticket["body"].as_str().unwrap().contains(TEXT));
        }
    }
}

#[tokio::test]
async fn r1216_plan_changes_must_reread_exact_revision_content_clock_and_each_independent_consent()
{
    let (f, item, confirm) = prepared().await;
    for (field, bad) in [
        ("revision", "2"),
        ("taskId", "task-other"),
        ("runId", "run-other"),
        ("generation", "other"),
        ("subscriptionId", "unrelated"),
    ] {
        let mut v = confirm.clone();
        v[field] = json!(bad);
        assert!(call(&f, &v).is_err(), "{field}");
    }
    for (field, bad) in [
        ("review", json!("a".repeat(64))),
        ("question", json!("other")),
        ("limitNano", json!("21")),
        ("limitNano", json!("020")),
        ("cancelPreviousPlan", json!(false)),
        ("discardPair", json!(false)),
        ("createNewPlan", json!(false)),
        ("approveNewLimit", json!(false)),
    ] {
        let mut v = confirm.clone();
        v["followup"][field] = bad;
        assert!(call(&f, &v).is_err(), "{field}");
    }
    assert_eq!(decision(&f, &item), confirm);
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE tasks SET revision=revision+1 WHERE id=?1",
            [item["taskId"].as_str().unwrap()],
        )
        .unwrap();
    assert!(call(&f, &confirm).is_err());
    assert_ne!(
        call(&f, &target(&f, &item)).unwrap()["review"],
        confirm["followup"]["review"]
    );
}

#[tokio::test]
async fn r1216_dispatch_fields_unknown_operations_or_extra_content_cannot_enter_plan_review() {
    let (f, item, decision) = prepared().await;
    for mut wrong in [item, decision] {
        for (key, value) in [
            ("dispatchId", json!(f.state.dispatch)),
            ("answer", Value::Null),
            ("report", json!({})),
            ("key", json!("not accepted")),
        ] {
            let mut mixed = wrong.clone();
            mixed[key] = value;
            assert!(
                serde_json::from_value::<review::Decision>(mixed).is_err(),
                "{key}"
            );
        }
        wrong["followup"]["text"] = json!("caller content");
        assert!(serde_json::from_value::<review::Decision>(wrong).is_err());
    }
}

#[tokio::test]
async fn r1216_owner_window_vault_and_original_subscription_must_survive_the_confirmation() {
    let (f, item, decision) = prepared().await;
    let decode = || serde_json::from_value(decision.clone()).unwrap();
    assert!(execute(&f.owner, "detached", f.state.epoch, decode()).is_err());
    assert!(execute(&f.owner, "main", f.state.epoch + 1, decode()).is_err());
    let other = f.owner.subscribe("detached").unwrap();
    assert!(
        !other
            .capabilities
            .iter()
            .any(|c| c == "model.geminiQuestionOnly")
    );
    assert!(
        f.owner
            .unsubscribe(item["subscriptionId"].as_str().unwrap())
    );
    assert!(call(&f, &decision).is_err());
    let mut second = decision;
    second["subscriptionId"] = target(&f, &item)["subscriptionId"].clone();
    assert!(call(&f, &second).is_err());
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    let fresh = target(&f, &item);
    assert!(
        execute(
            &f.owner,
            "main",
            f.owner.vault_epoch(),
            serde_json::from_value(fresh).unwrap()
        )
        .is_err()
    );
}

pub(in crate::orchestration::model_gateway::tests) async fn hosted(
    f: &mut Fixture,
    cli: &Path,
) -> (Plan, &'static str, &'static str) {
    connect(f, TURN);
    deliver(f).await;
    idle(f);
    let first = f.call("main", Value::Null).unwrap();
    let original = stage(f, &first);
    let change = decision(f, &target(f, &original));
    let plan = replace(f, &change);
    assert!(call(f, &change).is_err());
    assert_eq!(
        call(f, &target(f, &plan)).unwrap()["status"],
        "questionOnly"
    );
    (install(f, &plan, Some(cli)).await.unwrap(), QUESTION, TEXT)
}
