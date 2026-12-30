//! Exercise the same profile, policies, claim, signed statements and Core
//! commands as the two real reviews. No provider, login or user file.
use super::*;

#[path = "subscription_direct_limit_tests.rs"]
mod limit_tests;

fn data(n: usize) -> (Data, String, String, Another) {
    let (d, id) = funded_with_account(false, true, None, false, true);
    let account = build_budget_scope_key("verified-a", "claude-code", "local", &d.run, Some(200));
    if n > 1 {
        extend_with_account(&d, &id, n, Some(&account));
    }
    attest(&d, &id, &d.f.identity());
    let mut other = staggered(&d, "codex", "other", "verified-b");
    other.prior = covered(other.prior, 7);
    other.next["cycleStartMs"] = json!(190);
    other.settle(&d).unwrap();
    update(&d, 7 * n);
    d.install(&other.prior);
    assert_eq!(status(&d)["settledNano"], (n * 10 + 20).to_string());
    assert_eq!(
        d.owner
            .store_guard()
            .unwrap()
            .query_budget_status(&account)
            .unwrap()
            .settled_nano,
        (n * 10).to_string()
    );
    (d, id, account, other)
}

fn read(d: &Data, operation: Value) -> Result<Value, OrchestrationError> {
    call(
        &d.owner,
        json!({"type":"independentPeriods","operation":operation}),
    )
}

fn begin_read(d: &Data) -> Value {
    json!({"type":"begin","scopeKey":d.scope,"runId":d.run,"renewalReview":status(d)["renewalReview"]})
}

fn next(d: &Data, view: &Value) -> Result<Value, OrchestrationError> {
    read(
        d,
        json!({"type":"advance","ticket":view["ticket"],"checked":view["checked"]}),
    )
}

fn done(d: &Data, mut view: Value) -> Result<Value, OrchestrationError> {
    for _ in 0..64 {
        assert_eq!(view["status"], "scanning");
        assert!(view.get("accounts").is_none() && view.get("route").is_none());
        view = next(d, &view)?;
        if view["status"] != "scanning" {
            return Ok(view);
        }
    }
    panic!("unbounded independent review")
}

fn compare(d: &Data) -> Value {
    let first = read(d, begin_read(d)).unwrap();
    assert_eq!(first["selecting"], false);
    let card = done(d, first).unwrap();
    assert_eq!(card["status"], "compared");
    assert!(card.get("boundary").is_none() && card.get("route").is_none());
    card
}

fn row<'a>(card: &'a Value, provider: &str) -> &'a Value {
    card["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["provider"] == provider)
        .unwrap()
}

fn choose(card: &Value) -> Value {
    let account = row(card, "claude-code");
    assert_eq!(account["state"], "eligible");
    json!({"type":"select","confirmed":true,"ticket":card["ticket"],
        "reference":account["reference"],"accountAlias":account["accountAlias"]})
}

#[test]
fn r631_expired_participant_never_renews_the_run_and_single_account_requires_fresh_approval() {
    let (mut d, id, scope, _) = data(1);
    // Existing common and asynchronous run paths cannot infer this period.
    assert!(step(&d, &begin_local(&d)).is_err());
    assert_eq!(
        complete(&d, open(&d))["comparison"]["windows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let original = status(&d);
    let card = compare(&d);
    assert_eq!(card["allCurrent"], false);
    assert_eq!(card["gap"], false);
    let expired = row(&card, "codex");
    assert_eq!(expired["state"], "ended");
    assert_eq!(expired["reports"][0]["endMs"], 190);
    assert!(expired.get("reference").is_none());
    let live = row(&card, "claude-code");
    assert_eq!(live["reports"].as_array().unwrap().len(), 2);
    assert_eq!(live["reports"][1]["startMs"], 200);
    for secret in [
        "verified-a",
        "verified-b",
        "proof-",
        "signatureHex",
        "receiptId",
        "dispatchId",
        "nativeSession",
        "acct:",
    ] {
        assert!(!card.to_string().contains(secret), "{secret}");
    }
    let choice = choose(&card);
    let checking = read(&d, choice.clone()).unwrap();
    assert_eq!(checking["selecting"], true);
    assert!(read(&d, choice.clone()).is_err());
    let selected = done(&d, checking).unwrap();
    assert_eq!(selected["status"], "selected");
    assert_eq!(selected["route"]["scopeKey"], scope);
    assert_eq!(selected["route"]["accountAlias"], live["accountAlias"]);
    assert!(selected.get("boundary").is_none());
    assert!(read(&d, choice).is_err());
    assert_eq!(status(&d), original);
    let run_scope = std::mem::replace(&mut d.scope, scope);
    assert_eq!(
        status(&d)["renewalReview"],
        selected["route"]["renewalReview"]
    );
    let mut start = run(&d);
    start["type"] = json!("beginAccount");
    let proposal = finish(&d, op(&d, start).unwrap());
    let mut apply = confirmation(&d, &proposal);
    apply["inheritComposite"] = json!(true);
    apply["subscriptionBoundary"]["accountScope"] = json!(true);
    let mut wrong = apply.clone();
    wrong["subscriptionBoundary"]["batch"]["ticket"] = card["ticket"].clone();
    assert!(!d.send("main", "budget.set", wrong).ok);
    let receipt = d.send("main", "budget.set", apply.clone());
    assert!(receipt.ok, "{receipt:?}");
    assert_eq!(
        receipt.result.unwrap()["subscriptionRollover"]["accounts"],
        1
    );
    assert!(!d.send("main", "budget.set", apply).ok);
    assert_eq!(status(&d)["historicalSettledNano"], "10");
    d.scope = run_scope;
    assert_eq!(status(&d), original);
    assert_eq!(row(&compare(&d), "claude-code")["state"], "running");
    // An independent rollover must never bypass the original run ceiling.
    let mut s = d.owner.store_guard().unwrap();
    assert!(
        s.reserve_budget_turn(&d.scope, &id, "after", Some(1), true, now_ms())
            .is_err()
    );
    assert_eq!(
        s.query_budget_status(&d.scope).unwrap().reset_at_ms,
        Some(200)
    );
}

#[test]
fn r631_pages_recheck_both_ledgers_and_preserve_other_workflows() {
    let (d, _, scope, _) = data(17);
    let other = open(&d);
    let start = read(&d, begin_read(&d)).unwrap();
    assert_eq!(start["turns"], 18);
    assert!(forward(&d, &start).is_err());
    let part = next(&d, &start).unwrap();
    assert_eq!(part["checked"], 16);
    assert!(next(&d, &start).is_err());
    unrelated(&d, "401");
    let card = done(&d, part).unwrap();
    assert_eq!(complete(&d, other)["comparison"], card["comparison"]);
    let page = read(&d, choose(&card)).unwrap();
    assert_eq!(page["checked"], 0);
    let page = next(&d, &page).unwrap();
    unrelated(&d, "402");
    assert_eq!(done(&d, page).unwrap()["route"]["scopeKey"], scope);
    unchanged(&d);
}

#[test]
fn r631_destination_requires_an_unambiguous_existing_policy_and_exact_turns() {
    let (d, _, other) = seed(1);
    update(&d, 7);
    d.install(&other.prior);
    assert_eq!(row(&compare(&d), "claude-code")["state"], "missing");
    drop(d);
    for (reason, expected) in [
        ("duplicate", "ambiguous"),
        ("shared", "ambiguous"),
        ("dollars", "mismatch"),
        ("turn", "mismatch"),
        ("hold", "frozen"),
    ] {
        let (d, id, scope, _) = data(1);
        {
            let mut s = d.owner.store_guard().unwrap();
            match reason {
                "duplicate"|"shared"=>{
                    let wider=if reason=="shared"{scope.replace(&format!("run:{}",d.run),"run:*")}
                        else {scope.replace("reset:200","reset:210")};
                    s.set_budget_policy(&wider,500,Some(if reason=="shared"{200}else{210}),105).unwrap();
                }
                "dollars"=>assert_eq!(s.conn.execute(
                    "UPDATE budget_reservations SET settled_nano='11' WHERE scope_key=?1 AND dispatch_id=?2",
                    params![scope,id]).unwrap(),1),
                "turn"=>assert_eq!(s.conn.execute(
                    "UPDATE budget_reservations SET turn_id='other' WHERE scope_key=?1 AND dispatch_id=?2",
                    params![scope,id]).unwrap(),1),
                "hold"=>{s.reserve_budget_turn(&scope,&id,"another",Some(20),true,110).unwrap();}
                _=>unreachable!()
            }
        }
        let card = compare(&d);
        let selected = row(&card, "claude-code");
        assert_eq!(selected["state"], expected, "{reason}");
        assert!(selected.get("reference").is_none());
        unchanged(&d);
    }
}

#[test]
fn r631_gap_and_ended_windows_are_distinct_even_without_charges_in_between() {
    for (start, end) in [(190, 191), (191, 192)] {
        let (d, _, _, mut other) = data(1);
        let mut bridge = other.next.clone();
        bridge["reportId"] = json!("intermediate");
        bridge["cycleStartMs"] = json!(start);
        for key in ["cycleEndMs", "observedAtMs", "issuedAtMs"] {
            bridge[key] = json!(end);
        }
        d.install(&bridge);
        let view = compare(&d);
        assert_eq!(view["gap"], start > 190);
        assert_eq!(row(&view, "codex")["reports"].as_array().unwrap().len(), 2);
        let live = row(&view, "claude-code");
        assert_eq!(live["state"], if start > 190 { "gap" } else { "eligible" });
        assert_eq!(live.get("reference").is_some(), start == 190);
        other.next["cycleStartMs"] = json!(end);
        d.install(&other.next);
        let fresh = compare(&d);
        assert_eq!(fresh["allCurrent"], start == 190);
        assert!(!fresh.to_string().contains("reference"));
        unchanged(&d);
    }
}

#[test]
fn r631_old_choices_cancel_on_replacement_lock_equal_total_revision_and_new_account_activity() {
    for reason in [
        "lock",
        "cancel",
        "replacement",
        "pin",
        "turn",
        "report",
        "account",
        "renewed",
    ] {
        let (d, id, scope, other) = data(1);
        let card = compare(&d);
        let entry = read(&d, choose(&card)).unwrap();
        match reason {
            "lock" => {
                d.owner.on_vault_locked(now_ms()).unwrap();
                d.owner.on_vault_unlocked();
            }
            "cancel" => {
                read(&d, json!({"type":"cancel","ticket":entry["ticket"]})).unwrap();
            }
            "replacement" => {
                read(&d, begin_read(&d)).unwrap();
            }
            "pin" => d.f.pin(true),
            "turn" => invoice(&d.owner, &d.f, &id, 2, 7),
            "report" => {
                let mut changed = d.next.clone();
                changed["revision"] = json!(2);
                d.install(&changed);
            }
            "account" => d
                .owner
                .store_guard()
                .unwrap()
                .set_budget_policy(&scope, 45000, Some(200), 150)
                .unwrap(),
            "renewed" => d.install(&other.next),
            _ => unreachable!(),
        }
        assert!(next(&d, &entry).is_err(), "{reason}");
        assert!(next(&d, &entry).is_err());
        unchanged(&d);
    }
}

#[test]
fn r631_wrong_window_subject_old_receipt_and_unapproved_alias_cannot_open_a_destination() {
    let (d, _, scope, _) = data(1);
    let raw = begin_read(&d);
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    let mut action = json!({"type":"independentPeriods","operation":raw});
    assert!(execute(&d.owner, "other", epoch, request(action.clone())).is_err());
    action["operation"]["terms"] = run(&d)["terms"].clone();
    assert!(
        serde_json::from_value::<Request>(json!({"generation":"generation-a","action":action}))
            .is_err()
    );
    for (key, bad) in [
        ("scopeKey", json!(scope)),
        ("runId", json!("another")),
        ("renewalReview", json!("e".repeat(64))),
    ] {
        let mut forged = raw.clone();
        forged[key] = bad;
        assert!(read(&d, forged).is_err());
    }
    let card = compare(&d);
    let choice = choose(&card);
    for (key, bad) in [
        ("confirmed", json!(false)),
        ("reference", json!("f".repeat(64))),
        ("accountAlias", row(&card, "codex")["accountAlias"].clone()),
    ] {
        let mut forged = choice.clone();
        forged[key] = bad;
        assert!(read(&d, forged).is_err());
    }
    assert_eq!(
        done(&d, read(&d, choice).unwrap()).unwrap()["status"],
        "selected"
    );
    unchanged(&d);
}

#[test]
fn r631_verified_but_unreleased_run_charge_stays_frozen_for_every_account() {
    let (d, id, _, _) = data(1);
    d.owner
        .commit(|s| {
            s.reserve_budget_turn(&d.scope, &id, "held", Some(20), true, 104)?;
            s.record_reservation_request_link(
                &id,
                "held",
                Some("held"),
                Some("native-held"),
                Some("receipt-held"),
                104,
            )?;
            let mut bill = d.f.invoice(&id);
            bill["nativeTurn"] = json!("native-held");
            bill["reservationTurnId"] = json!("held");
            bill["receiptId"] = json!("receipt-held");
            bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
            bill["totalNano"] = json!("10");
            s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
            Ok(())
        })
        .unwrap();
    let mut prior = covered(d.previous.clone(), 14);
    prior["revision"] = json!(3);
    d.install(&prior);
    let view = compare(&d);
    assert_eq!(view["frozen"], true);
    assert_eq!(row(&view, "claude-code")["state"], "frozen");
    assert!(!view.to_string().contains("reference"));
    assert_eq!(status(&d)["reservedNano"], "20");
    unchanged(&d);
}

#[test]
fn r631_same_account_name_from_two_issuers_is_visible_but_never_selectable() {
    let (d, id) = direct(false, true);
    attest(&d, &id, &d.f.identity());
    let mut other = staggered(&d, "claude-code", "other", "verified-a");
    other.prior = covered(other.prior, 7);
    other.settle(&d).unwrap();
    update(&d, 7);
    d.install(&other.prior);
    let view = compare(&d);
    assert_eq!(view["ambiguous"], true);
    assert_ne!(
        view["accounts"][0]["issuerAlias"],
        view["accounts"][1]["issuerAlias"]
    );
    assert!(!view.to_string().contains("reference"));
    unchanged(&d);
}

#[test]
fn r631_automation_and_replaced_run_binding_stay_outside_the_direct_account_route() {
    for field in ["trigger", "automation", "owner"] {
        let (d, _, _, _) = data(1);
        let card = compare(&d);
        let request = choose(&card);
        {
            let s = d.owner.store_guard().unwrap();
            let changes=match field {
                "trigger"=>s.conn.execute(
                    "UPDATE tasks SET spec_json=json_set(spec_json,'$.triggerId','legacy') WHERE run_id=?1",[&d.run]),
                "automation"=>s.conn.execute(
                    "INSERT INTO automation_run_budgets(run_id,trigger_id,scope_key,estimated_nano,turn_mode)
                       VALUES(?1,'test',?2,'10','strict')",params![d.run,d.scope]),
                "owner"=>s.conn.execute("UPDATE runs SET base_ref='changed' WHERE id=?1",[&d.run]),
                _=>unreachable!()
            }.unwrap();
            assert!(changes > 0);
        }
        if field == "owner" {
            let start = read(&d, request).unwrap();
            assert!(next(&d, &start).is_err());
        } else {
            assert!(read(&d, request).is_err());
            assert!(read(&d, begin_read(&d)).is_err());
        }
        unchanged(&d);
    }
}

#[test]
fn r631_many_turns_on_one_account_do_not_make_an_independent_account_comparison() {
    let (d, id) = direct(false, true);
    extend(&d, &id, 2);
    attest(&d, &id, &d.f.identity());
    update(&d, 14);
    let start = read(&d, begin_read(&d)).unwrap();
    let absent = done(&d, start.clone()).unwrap();
    assert_eq!(absent["status"], "absent");
    assert_eq!(absent["turns"], 2);
    assert!(absent.get("accounts").is_none() && absent.get("ticket").is_none());
    assert!(next(&d, &start).is_err());
    unchanged(&d);
}
