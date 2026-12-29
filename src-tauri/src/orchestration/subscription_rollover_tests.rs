//! Production subscription and budget commands on disposable signed facts.
use super::*;

#[path = "subscription_independent_tests.rs"]
mod independent;

fn status(d: &Data) -> Value {
    d.send("main", "budget.status", json!({"scopeKey":d.scope}))
        .result
        .unwrap()
}

fn covered(mut bill: Value, used: usize) -> Value {
    bill["observedAtMs"] = json!(120);
    bill["issuedAtMs"] = json!(121);
    let granted = 100.max(used);
    bill["usedNano"] = json!(used.to_string());
    bill["remainingNano"] = json!((granted - used).to_string());
    bill["grantedNano"] = json!(granted.to_string());
    bill
}

fn update(d: &Data, used: usize) {
    let mut prior = covered(d.previous.clone(), used);
    prior["revision"] = json!(2);
    d.install(&prior);
}

fn seed(turns: usize) -> (Data, String, Another) {
    let (d, id) = direct(false, true);
    if turns > 1 {
        extend(&d, &id, turns);
    }
    attest(&d, &id, &d.f.identity());
    let mut second = staggered(&d, "codex", "other", "verified-b");
    second.next["cycleStartMs"] = json!(190);
    second.prior = covered(second.prior, 7);
    second.settle(&d).unwrap();
    (d, id, second)
}

fn ready_data() -> (Data, String) {
    let (d, id, other) = seed(1);
    update(&d, 7);
    other.pair(&d);
    (d, id)
}

fn action_for(d: &Data, target: Value) -> Value {
    let current = status(d);
    let mut terms = json!({"expectedResetAtMs":200,"resetAtMs":d.next["cycleEndMs"].as_i64().unwrap()-120000,"limitNano":"49"});
    if let Some(review) = current.get("carryReview") {
        terms["carryReview"] = review.clone();
    }
    json!({"type":"beginLocal","target":target,"scopeKey":d.scope,"renewalReview":current["renewalReview"],"terms":terms})
}

fn run(d: &Data) -> Value {
    action_for(d, json!({"runId":d.run}))
}

fn begin_local(d: &Data) -> Value {
    let progress = op(d, run(d)).unwrap();
    assert_eq!(progress["localPeriod"], true);
    assert!(progress.get("boundary").is_none());
    progress
}

fn confirmation(d: &Data, ready: &Value) -> Value {
    let offer = &ready["boundary"];
    let terms = &offer["terms"];
    let consents = offer["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| json!({"confirmed":true,"accountAlias":a["accountAlias"],"review":a["review"]}))
        .collect::<Vec<_>>();
    let mut decision = ready["target"].clone();
    decision["confirmed"] = json!(true);
    decision["review"] = offer["review"].clone();
    decision["batch"] = json!({"ticket":ready["ticket"],"turns":ready["turns"]});
    decision["accountConsents"] = json!(consents);
    decision["localPeriod"] = terms.clone();
    if decision.get("trigger").is_some() {
        decision["coverage"] =
            json!({"occurrences":offer["comparison"]["occurrences"],"turns":ready["turns"]});
    }
    let mut request = json!({"scopeKey":d.scope,"limitNano":terms["limitNano"],"resetAtMs":terms["resetAtMs"],
        "renewExpectedResetAtMs":terms["expectedResetAtMs"],"renewalReview":ready["renewalReview"],
        "subscriptionBoundary":decision});
    if let Some(review) = terms.get("carryReview") {
        request["carryReview"] = review.clone();
        request["subscriptionBoundary"]["carryConfirmed"] = json!(true);
    }
    request
}

fn accepted(d: &Data) -> Value {
    confirmation(d, &finish(d, begin_local(d)))
}

fn unchanged(d: &Data) {
    d.original();
    let store = d.owner.store_guard().unwrap();
    let partial:bool=store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM audit_log WHERE policy='billing.subscription.local-rollover.v1')
         OR EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=?1)",[&d.scope],|r|r.get(0)
    ).unwrap();
    assert!(!partial);
}

#[test]
fn r461_manual_local_approval_renews_once_without_repricing_or_moving_credits() {
    let (d, id) = ready_data();
    assert!(lookup(&d).unwrap()["boundary"].is_null());
    assert_eq!(step(&d, &scan(&d)).unwrap()["status"], "absent");
    let before = complete(&d, open(&d));
    let progress = begin_local(&d);
    let ready = finish(&d, progress);
    let offer = &ready["boundary"];
    assert_eq!(offer["comparison"], before["comparison"]);
    assert_eq!(offer["receipt"]["reports"], 4);
    assert_eq!(offer["receipt"]["held"], 0);
    assert_ne!(offer["terms"]["resetAtMs"], d.next["cycleEndMs"]);
    let accounts = offer["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 2);
    assert_ne!(accounts[0]["review"], accounts[1]["review"]);
    assert_ne!(accounts[0]["currency"], accounts[1]["currency"]);
    assert_ne!(
        accounts[0]["reports"][1]["startMs"],
        accounts[1]["reports"][1]["startMs"]
    );
    assert!(offer.get("endMs").is_none());
    let request = confirmation(&d, &ready);
    assert!(!request.to_string().contains("remainingNano"));
    assert!(!d.send("other", "budget.set", request.clone()).ok);
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let command = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: uuid::Uuid::new_v4().to_string(),
        command: "budget.set".into(),
        params: request.clone(),
    };
    let mut other = actor.clone();
    other.device_id = None;
    let mut foreign = command.clone();
    foreign.request_id = uuid::Uuid::new_v4().to_string();
    assert!(!d.owner.execute(&other, foreign).ok);
    unchanged(&d);
    unrelated(&d, "304");
    let done = d.owner.execute(&actor, command.clone());
    assert!(done.ok, "{done:?}");
    let receipt = done.result.unwrap();
    assert_eq!(receipt["subscriptionRollover"], offer["receipt"]);
    assert_eq!(receipt["subscriptionBoundaryReview"], offer["review"]);
    assert_eq!(receipt["resetAtMs"], request["resetAtMs"]);
    assert_eq!(receipt["historicalSettledNano"], "30");
    assert_eq!(receipt["limitNano"], "49");
    assert_eq!(receipt["lateSettledCarryNano"], "0");
    assert_eq!(receipt["settledNano"], "0");
    assert_eq!(d.owner.execute(&actor, command).result.unwrap(), receipt);
    assert!(!d.send("main", "budget.set", request).ok);
    assert_eq!(status(&d)["closedPeriods"].as_array().unwrap().len(), 1);
    let raw: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='billing.subscription.local-rollover.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let audit: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(audit["receipt"], offer["receipt"]);
    assert_eq!(
        audit["accountReviews"],
        json!([accounts[0]["review"], accounts[1]["review"]])
    );
    for secret in [
        "accountAlias",
        "issuerAlias",
        "verified-",
        "signatureHex",
        "native-",
        "reportId",
        "dispatchId",
        "receipt-",
    ] {
        assert!(!raw.contains(secret), "{secret}");
    }
    // A later positive correction belongs to the old turn. The successor
    // receives only its dollar delta and cannot borrow another user's credit.
    invoice(&d.owner, &d.f, &id, 2, 5);
    let after = status(&d);
    assert_eq!(after["historicalSettledNano"], "32");
    assert_eq!(after["lateSettledCarryNano"], "2");
    assert_eq!(after["closedPeriods"][0], receipt["closedPeriods"][0]);
}

#[test]
fn r461_refuses_gap_stale_ambiguous_unobserved_or_inconsistent_account() {
    for cause in [
        "gap",
        "missing",
        "old",
        "currency",
        "expired",
        "end",
        "repeated",
        "plan",
        "unobserved",
        "overdraw",
        "same",
    ] {
        let (d, _, mut other) = if cause == "same" {
            let (d, id) = direct(false, true);
            attest(&d, &id, &d.f.identity());
            let mut extra = add(&d, "codex", "verified-b", "other");
            extra.prior = covered(extra.prior, 7);
            extra.settle(&d).unwrap();
            (d, id, extra)
        } else {
            seed(1)
        };
        if cause != "unobserved" {
            update(&d, if cause == "overdraw" { 6 } else { 7 });
        }
        match cause {
            "gap" => other.next["cycleStartMs"] = json!(191),
            "old" => other.prior["observedAtMs"] = json!(107),
            "expired" => other.next["cycleEndMs"] = json!(300),
            "end" => other.next["cycleEndMs"] = json!(now_ms() + 60000),
            "currency" => other.next["currency"] = json!("USD"),
            "plan" => other.next["planId"] = json!("another"),
            "repeated" => other.next["reportId"] = d.next["reportId"].clone(),
            // Extra use reported on another account cannot offset overdraw.
            "overdraw" => other.prior = covered(other.prior, 50),
            _ => {}
        }
        d.install(&other.prior);
        if cause != "missing" {
            d.install(&other.next);
        }
        let read = complete(&d, open(&d));
        assert_eq!(read["status"], "compared", "{cause}");
        let start = begin_local(&d);
        assert!(step(&d, &start).is_err(), "{cause}");
        assert!(step(&d, &start).is_err());
        unchanged(&d);
    }
}

#[test]
fn r461_spliced_older_partial_or_reordered_consent_never_closes_a_budget() {
    let (d, _) = ready_data();
    let old = accepted(&d);
    for cause in [
        "omit",
        "legacy",
        "moved",
        "time",
        "limit",
        "extra",
        "partial",
        "duplicate",
        "reverse",
        "decline",
        "old",
        "wrong",
        "empty",
        "review",
        "comparison",
    ] {
        let correct = accepted(&d);
        let mut value = correct.clone();
        let b = &mut value["subscriptionBoundary"];
        match cause {
            "omit" => {
                b.as_object_mut().unwrap().remove("localPeriod");
            }
            "legacy" => {
                b.as_object_mut().unwrap().remove("batch");
            }
            "moved" => b["runId"] = json!("other"),
            "time" => value["resetAtMs"] = d.next["cycleEndMs"].clone(),
            "limit" => value["limitNano"] = json!("50"),
            "extra" => b["carryConfirmed"] = json!(true),
            "partial" => {
                b["accountConsents"].as_array_mut().unwrap().pop();
            }
            "duplicate" => b["accountConsents"][0] = b["accountConsents"][1].clone(),
            "reverse" => b["accountConsents"].as_array_mut().unwrap().reverse(),
            "decline" => b["accountConsents"][0]["confirmed"] = json!(false),
            "old" => {
                b["accountConsents"][1] = old["subscriptionBoundary"]["accountConsents"][1].clone()
            }
            "wrong" => b["localPeriod"]["resetAtMs"] = json!(500),
            "empty" => b["accountConsents"] = json!([]),
            "review" => b["review"] = old["subscriptionBoundary"]["review"].clone(),
            "comparison" => b["batch"]["ticket"] = open(&d)["ticket"].clone(),
            _ => unreachable!(),
        }
        assert!(!d.send("main", "budget.set", value).ok, "{cause}");
        if !matches!(cause, "comparison" | "legacy") {
            assert!(!d.send("main", "budget.set", correct).ok, "{cause}");
        }
        unchanged(&d);
    }
}

#[path = "subscription_account_period_tests.rs"]
mod account_policy;

#[path = "subscription_account_run_tests.rs"]
mod shared_account;

#[path = "subscription_rollover_lifecycle_tests.rs"]
mod lifecycle;

#[path = "subscription_project_tests.rs"]
mod project_accounts;
