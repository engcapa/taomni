use super::*;

fn funded_runs(count: usize) -> (Data, String, String) {
    let (mut d, dispatch) = funded_policy(false, true, Some("verified-a"), true);
    if count > 1 {
        extend(&d, &dispatch, count);
    }
    attest(&d, &dispatch, &d.f.identity());
    let another = d
        .owner
        .commit(|s| {
            Ok(s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "project".into(),
                    base_ref: "main".into(),
                    objective: "second run".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                101,
            )?
            .0)
        })
        .unwrap();
    let original = std::mem::replace(&mut d.run, another.clone());
    let mut second = Another::for_provider(&d, "verified-a", "test", "claude-code");
    d.run = original;
    let id = second.bill["dispatchId"].as_str().unwrap().to_owned();
    attest(&d, &id, &second.bill["identity"]);
    second.bill["subscription"]["planId"] = json!("monthly");
    second.settle(&d).unwrap();
    update(&d, 7 * (count + 1));
    assert_eq!(status(&d)["settledNano"], ((count + 1) * 10).to_string());
    (d, another, id)
}

fn opening(d: &Data) -> Value {
    let mut operation = run(d);
    operation["type"] = json!("beginAccountRuns");
    operation
}

fn first(d: &Data) -> Value {
    let start = op(d, opening(d)).unwrap();
    assert_eq!(start["status"], "scanning");
    assert_eq!(start["accountScope"], true);
    assert_eq!(start["allRuns"], true);
    assert_eq!(start["localPeriod"], true);
    assert!(start.get("runs").is_none() && start.get("boundary").is_none());
    start
}

fn confirmation_for(d: &Data, ready: &Value) -> Value {
    let mut result = confirmation(d, ready);
    result["inheritComposite"] = json!(true);
    let choice = &mut result["subscriptionBoundary"];
    choice["accountScope"] = json!(true);
    choice["allRuns"] = json!(true);
    choice["runConsents"] = Value::Array(
        ready["boundary"]["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| json!({"runId":item["runId"],"review":item["review"],"confirmed":true}))
            .collect(),
    );
    result
}

fn approve(d: &Data) -> Value {
    confirmation_for(d, &finish(d, first(d)))
}

fn kept(d: &Data) {
    unchanged(d);
    let saved: i64 = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE policy='billing.subscription.account-runs.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(saved, 0);
}

#[test]
fn r511_all_contributors_must_be_checked_before_one_shared_local_budget_can_renew() {
    let (d, other, _) = funded_runs(2);
    let ready = finish(&d, first(&d));
    let offer = &ready["boundary"];
    let rows = offer["runs"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(offer["receipt"]["accounts"], 1);
    assert_eq!(offer["receipt"]["runs"], 2);
    assert_eq!(offer["receipt"]["turns"], 3);
    assert_ne!(rows[0]["review"], rows[1]["review"]);
    assert!(rows[0]["runId"].as_str().unwrap() < rows[1]["runId"].as_str().unwrap());
    for (id, n) in [(&d.run, 2), (&other, 1)] {
        let row = rows
            .iter()
            .find(|v| v["runId"].as_str() == Some(id.as_str()))
            .unwrap();
        assert_eq!(row["turns"], n);
        assert_eq!(row["netNano"], (10 * n).to_string());
        assert_eq!(row["coveredNano"], (7 * n).to_string());
    }
    let req = confirmation_for(&d, &ready);
    let receipt = d.send("main", "budget.set", req.clone());
    assert!(receipt.ok, "{receipt:?}");
    let response = receipt.result.unwrap();
    assert_eq!(response["subscriptionRollover"], offer["receipt"]);
    assert_eq!(response["closedPeriods"][0]["closingSettledNano"], "30");
    assert_eq!(response["scopeKey"], d.scope);
    assert!(d.scope.contains("|run:*|"));
    assert!(!d.send("main", "budget.set", req).ok);
    let raw: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='billing.subscription.account-runs.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for original in [
        other.as_str(),
        d.run.as_str(),
        "verified-a",
        "proof-7",
        "nativeSession",
        "monthly",
        "signatureHex",
    ] {
        assert!(!raw.contains(original));
    }
    let log: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(log["runReviews"].as_array().unwrap().len(), 2);
    assert_eq!(log["receipt"], offer["receipt"]);
}

#[test]
fn r511_no_double_use_of_single_run_and_all_run_tickets_or_trigger_and_local_requests() {
    let (d, _, _) = funded_runs(1);
    for kind in ["beginAccount", "beginLocal"] {
        let mut start = opening(&d);
        start["type"] = json!(kind);
        assert!(op(&d, start).is_err());
    }
    for scope in [
        d.scope.replace("run:*", &format!("run:{}", d.run)),
        d.scope.replace("verified-a", "*"),
        d.scope.replace("src:claude-code", "src:*"),
        d.scope.replace("env:local", "env:*"),
        d.scope.replace("reset:200", "reset:0200"),
    ] {
        let mut bad = opening(&d);
        bad["scopeKey"] = json!(scope);
        assert!(op(&d, bad).is_err());
    }
    let mut bad = opening(&d);
    bad["target"] = json!({"trigger":{"kind":"cron","id":"job","projectId":"project"}});
    assert!(op(&d, bad).is_err());
    kept(&d);
}

#[test]
fn r511_missing_reordered_replayed_or_partially_accepted_run_decisions_never_change_the_policy() {
    let (d, _, _) = funded_runs(1);
    let before = approve(&d);
    for op in 0..9 {
        let mut request = approve(&d);
        let choice = &mut request["subscriptionBoundary"];
        match op {
            0 => {
                choice.as_object_mut().unwrap().remove("runConsents");
            }
            1 => choice["runConsents"].as_array_mut().unwrap().reverse(),
            2 => choice["runConsents"][0]["confirmed"] = json!(false),
            3 => choice["runConsents"][0] = choice["runConsents"][1].clone(),
            4 => choice["runConsents"] = before["subscriptionBoundary"]["runConsents"].clone(),
            5 => choice["allRuns"] = json!(false),
            6 => choice["runConsents"][1]["runId"] = json!("another-run"),
            7 => {
                choice.as_object_mut().unwrap().remove("accountScope");
            }
            _ => {
                request.as_object_mut().unwrap().remove("inheritComposite");
            }
        }
        assert!(!d.send("main", "budget.set", request).ok, "{op}");
        kept(&d);
    }
}

#[test]
fn r511_same_owner_project_lead_and_live_or_settled_state_are_required_for_every_run() {
    for update in [
        "project_id='other'",
        "coordinator_principal='other'",
        "lead_agent='Codex'",
        "state='frozen'",
    ] {
        let (d, other, _) = funded_runs(1);
        let pending = approve(&d);
        d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(&format!("UPDATE runs SET {update} WHERE id=?1"), [other])
            .unwrap();
        assert!(!d.send("main", "budget.set", pending).ok, "{update}");
        let progress = first(&d);
        assert!(step(&d, &progress).map_or(true, |v| v["status"] == "absent"));
        kept(&d);
    }
}

#[test]
fn r511_settled_contributors_remain_visible_but_cannot_replace_the_anchor() {
    let (d, other, _) = funded_runs(1);
    let older = approve(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE runs SET state='settled',settled_at=170 WHERE id=?1",
            [&other],
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", older).ok);
    let mut wrong = opening(&d);
    wrong["target"]["runId"] = json!(other);
    assert!(op(&d, wrong).is_err());
    let view = finish(&d, first(&d));
    assert!(
        view["boundary"]["runs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["runId"] == other && row["state"] == "settled")
    );
    assert!(d.send("main", "budget.set", confirmation_for(&d, &view)).ok);
}

#[test]
fn r511_an_automated_occurrence_or_an_unfunded_anchor_cannot_borrow_shared_budget_authority() {
    let (d, other, _) = funded_runs(1);
    let additional = d
        .owner
        .commit(|s| {
            Ok(s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "project".into(),
                    base_ref: "main".into(),
                    objective: "unused".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                102,
            )?
            .0)
        })
        .unwrap();
    let mut wrong = opening(&d);
    wrong["target"]["runId"] = json!(additional);
    let pending = op(&d, wrong).unwrap();
    assert!(step(&d, &pending).is_err());
    let reviewed = approve(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE tasks SET spec_json=json_set(spec_json,'$.kind','cron') WHERE run_id=?1",
            [other],
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", reviewed).ok);
    assert!(step(&d, &first(&d)).is_err());
    kept(&d);
}

#[test]
fn r511_no_run_names_before_the_last_page_or_after_a_missing_login() {
    let (d, _, id) = funded_runs(17);
    let page = step(&d, &first(&d)).unwrap();
    assert_eq!(page["checked"], 16);
    assert!(page.get("runs").is_none() && page.get("boundary").is_none());
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "DELETE FROM dispatch_billing_pins WHERE dispatch_id=?1",
            [id],
        )
        .unwrap();
    assert!(step(&d, &page).map_or(true, |r| r["status"] == "absent"));
    kept(&d);
}

#[test]
fn r511_relock_cancellation_and_revised_invoices_withdraw_the_original_run_set() {
    let (d, _, _) = funded_runs(1);
    let first_review = approve(&d);
    let ticket = &first_review["subscriptionBoundary"]["batch"]["ticket"];
    assert_eq!(
        op(&d, json!({"type":"cancel","ticket":ticket})).unwrap()["status"],
        "cancelled"
    );
    assert!(!d.send("main", "budget.set", first_review).ok);
    let pending = approve(&d);
    let id = d.previous["dispatchId"].as_str().unwrap();
    invoice(&d.owner, &d.f, id, 2, 7);
    assert!(!d.send("main", "budget.set", pending).ok);
    let locked = approve(&d);
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(!d.send("main", "budget.set", locked).ok);
    kept(&d);
}
