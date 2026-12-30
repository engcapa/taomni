//! Hosted Linux only. Exercise the production admission, signed filing,
//! review, replacement and budget writer with private disposable slots.
use super::*;

fn review_period(d: &Data, reset: i64, revision: &str) -> Value {
    let mut request = shared_request(d);
    request["terms"]["expectedResetAtMs"] = json!(reset);
    let ready = finish(d, op(d, request).unwrap());
    let offer = &ready["boundary"];
    let windows = offer["comparison"]["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0]["turns"], 2);
    assert_eq!(windows[0]["throughReportNano"], "14");
    assert_eq!(windows[0]["usedNano"], "14");
    assert_eq!(windows[0]["netNano"], "20");
    assert_eq!(windows[0]["comparison"], "equal");
    assert_eq!(offer["receipt"]["reports"], 1);
    assert_eq!(offer["receipt"]["sharedCycles"], 1);
    assert_eq!(
        offer["receipt"]["revisions"],
        revision.parse::<i64>().unwrap()
    );
    let periods = offer["cycleReviews"].as_array().unwrap();
    assert_eq!(periods.len(), 1);
    let portions = periods[0]["portions"].as_array().unwrap();
    assert_eq!(portions.len(), 2);
    assert_eq!(portions[0]["credentialGeneration"], "3");
    assert_eq!(portions[0]["revision"], "1");
    assert_eq!(portions[0]["usedNano"], "7");
    assert_eq!(portions[0]["remainingNano"], "93");
    assert_eq!(portions[1]["credentialGeneration"], "4");
    assert_eq!(portions[1]["firstRevision"], "2");
    assert_eq!(portions[1]["revision"], revision);
    assert_eq!(portions[1]["usedNano"], "14");
    assert_eq!(portions[1]["remainingNano"], "86");
    for row in portions {
        assert_eq!(row["coveredNano"], "7");
        assert_eq!(row["turns"], 1);
        assert_eq!(row["netNano"], "10");
    }
    for value in [
        "next-login",
        "verified-a",
        "private-old",
        "second-proof",
        "plan-first",
        "credential.json",
    ] {
        assert!(!offer.to_string().contains(value), "{value}");
    }
    let mut decision = fx::approved(d, &ready);
    let fields = &mut decision["subscriptionBoundary"];
    fields["allRotations"] = json!(true);
    fields["includeSharedCycles"] = json!(true);
    fields["rotationConsents"] = Value::Array(
        offer["logins"]
            .as_array()
            .unwrap()
            .iter()
            .map(consent)
            .collect(),
    );
    fields["cycleConsents"]=Value::Array(periods.iter().map(|item|
        json!({"confirmed":true,"review":item["review"],"startMs":item["startMs"],"endMs":item["endMs"]})
    ).collect());
    decision
}

#[test]
#[ignore = "Hosted Linux with two isolated scheduled slots, genuine private-file checks and disposable signed balances"]
fn native_agent_shared_cycle_checks_each_login_and_rolls_over_one_signed_allowance_once() {
    let (d, reset, original, live) = rotation_fixture(true);
    let mut old = requested(&d);
    old["terms"]["expectedResetAtMs"] = json!(reset);
    assert!(step(&d, &op(&d, old).unwrap()).is_err());
    let approved = review_period(&d, reset, "2");
    assert!(!d.send("other", "budget.set", approved.clone()).ok);
    let mut changed = d.next.clone();
    changed["revision"] = json!(3);
    d.install(&changed);
    assert!(
        !d.send("main", "budget.set", approved).ok,
        "new signed revision with equal amounts"
    );
    let proof = original.join("credential.proof.json");
    let stale = review_period(&d, reset, "3");
    let bytes = std::fs::read(&proof).unwrap();
    write_private_file(&proof, &bytes).unwrap();
    assert!(!d.send("main", "budget.set", stale).ok);
    let invalid = review_period(&d, reset, "3");
    let current = live.join("credential.json");
    write_private_file(&current, b"wrong").unwrap();
    assert!(!d.send("main", "budget.set", invalid).ok);
    write_private_file(&current, b"private-new").unwrap();
    let cancelled = review_period(&d, reset, "3");
    assert_eq!(
        op(
            &d,
            json!({"type":"cancel","ticket":cancelled["subscriptionBoundary"]["batch"]["ticket"]})
        )
        .unwrap()["status"],
        "cancelled"
    );
    assert!(!d.send("main", "budget.set", cancelled).ok);
    for key in ["confirmed", "startMs", "endMs", "review"] {
        let mut missing = review_period(&d, reset, "3");
        missing["subscriptionBoundary"]["cycleConsents"][0]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(!d.send("main", "budget.set", missing).ok, "{key}");
    }
    let mut mixed = review_period(&d, reset, "3");
    let approval = mixed["subscriptionBoundary"].as_object_mut().unwrap();
    approval.remove("includeSharedCycles");
    approval.remove("cycleConsents");
    assert!(!d.send("main", "budget.set", mixed).ok);
    assert_eq!(status(&d)["resetAtMs"], reset);
    assert_eq!(status(&d)["settledNano"], "20");
    let approved = review_period(&d, reset, "3");
    let result = d.send("main", "budget.set", approved.clone());
    assert!(result.ok, "{result:?}");
    let done = result.result.unwrap();
    assert_eq!(done["closedPeriods"].as_array().unwrap().len(), 1);
    assert_eq!(done["closedPeriods"][0]["previousResetAtMs"], reset);
    assert_eq!(done["historicalSettledNano"], "20");
    let receipt = &done["subscriptionRollover"];
    assert_eq!(receipt["reports"], 1);
    assert_eq!(receipt["logins"], 2);
    assert_eq!(receipt["sharedCycles"], 1);
    assert_eq!(receipt["revisions"], 3);
    assert_eq!(
        choose(&d.owner, json!({}))["items"][0]["credentialGeneration"],
        "4"
    );
    assert!(!d.send("main", "budget.set", approved).ok);
    let s = d.owner.store_guard().unwrap();
    let (count, document): (i64, String) = s
        .conn
        .query_row(
            "SELECT COUNT(*),MIN(result) FROM audit_log
        WHERE policy='billing.subscription.account-shared-cycles.v1'
        AND decision='confirmed' AND actor='desktop:main'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(count, 1);
    let audit: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(audit["receipt"], *receipt);
    assert_eq!(audit["cycleReviews"].as_array().unwrap().len(), 1);
    assert_eq!(audit["loginReviews"].as_array().unwrap().len(), 2);
    for key in [
        "verified-a",
        "private-old",
        "private-new",
        "next-login",
        "second-proof",
        "plan-first",
        "usedNano",
    ] {
        assert!(!document.contains(key), "{key}");
    }
}

#[test]
#[ignore = "Hosted Linux only with signed private slots and two actual scheduled switches"]
fn native_agent_scheduled_window_matches_real_rotation_and_both_period_layouts() {
    for shared in [false, true] {
        let (d, reset, _original, _live) = rotation_case(shared, true);
        let review = || {
            if shared {
                review_period(&d, reset, "2")
            } else {
                decide(&d, reset)
            }
        };
        let mut incomplete = review();
        let rows = &mut incomplete["subscriptionBoundary"]["rotationConsents"];
        assert!(rows[0].get("approvedStartMs").is_none());
        assert_eq!(rows[1]["approvedStartMs"], reset - 8_000);
        rows[1].as_object_mut().unwrap().remove("approvedStartMs");
        assert!(!d.send("main", "budget.set", incomplete).ok);
        let mut changed = review();
        changed["subscriptionBoundary"]["rotationConsents"][1]["approvedStartMs"] =
            json!(reset - 7_999);
        assert!(!d.send("main", "budget.set", changed).ok);
        assert_eq!(status(&d)["resetAtMs"], reset);
        assert_eq!(status(&d)["settledNano"], "20");
        let approved = review();
        let result = d.send("main", "budget.set", approved.clone());
        assert!(result.ok, "{result:?}");
        let done = result.result.unwrap();
        let receipt = &done["subscriptionRollover"];
        assert_eq!(receipt["reports"], if shared { 1 } else { 2 });
        assert_eq!(receipt["logins"], 2);
        assert_eq!(receipt["projects"], 2);
        assert_eq!(done["closedPeriods"][0]["previousResetAtMs"], reset);
        assert_eq!(done["historicalSettledNano"], "20");
        assert!(!d.send("main", "budget.set", approved).ok);
    }
}

#[test]
#[ignore = "Hosted Linux only with an actual handoff, persistent series and two signed billing layouts"]
fn native_agent_account_renewal_preserves_the_remaining_preapproved_login_without_funding_it() {
    for shared in [false, true] {
        let (d, reset, _original, _live) = series_case(shared, true, true);
        let before = choose(&d.owner, json!({}));
        let future = &before["rotation"]["series"];
        assert_eq!(future["windows"].as_array().unwrap().len(), 1);
        assert_eq!(future["windows"][0]["credentialGeneration"], "5");
        assert_eq!(future["verified"], true);
        let review = || {
            if shared {
                review_period(&d, reset, "2")
            } else {
                decide(&d, reset)
            }
        };
        let mut incomplete = review();
        let row = &mut incomplete["subscriptionBoundary"]["rotationConsents"][1];
        assert_eq!(
            row["seriesApproval"],
            json!({"approvedAtMs":future["approvedAtMs"],"position":1,"total":2})
        );
        row.as_object_mut().unwrap().remove("seriesApproval");
        assert!(!d.send("main", "budget.set", incomplete).ok);
        let mut changed = review();
        changed["subscriptionBoundary"]["rotationConsents"][1]["seriesApproval"]["total"] =
            json!(3);
        assert!(!d.send("main", "budget.set", changed).ok);
        assert_eq!(status(&d)["resetAtMs"], reset);
        assert_eq!(status(&d)["settledNano"], "20");
        let approval = review();
        let done = d.send("main", "budget.set", approval.clone());
        assert!(done.ok, "{done:?}");
        let closed = done.result.unwrap();
        assert_eq!(closed["historicalSettledNano"], "20");
        assert_eq!(closed["subscriptionRollover"]["logins"], 2);
        assert_eq!(
            closed["subscriptionRollover"]["reports"],
            if shared { 1 } else { 2 }
        );
        assert_eq!(choose(&d.owner, json!({}))["rotation"], before["rotation"]);
        assert!(!d.send("main", "budget.set", approval).ok);
    }
}
