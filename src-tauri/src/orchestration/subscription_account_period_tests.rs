use super::*;

fn data(n: usize) -> (Data, String) {
    let (d, dispatch) = funded(false, true, Some("verified-a"));
    if n > 1 {
        extend(&d, &dispatch, n);
    }
    attest(&d, &dispatch, &d.f.identity());
    update(&d, 7 * n);
    (d, dispatch)
}

fn opening(d: &Data) -> Value {
    let mut action = run(d);
    action["type"] = json!("beginAccount");
    action
}

fn first(d: &Data) -> Value {
    let start = op(d, opening(d)).unwrap();
    assert_eq!(start["localPeriod"], true);
    assert_eq!(start["accountScope"], true);
    assert_eq!(start["status"], "scanning");
    assert!(start.get("boundary").is_none());
    start
}

fn approve(d: &Data, ready: &Value) -> Value {
    let mut value = confirmation(d, ready);
    value["inheritComposite"] = json!(true);
    value["subscriptionBoundary"]["accountScope"] = json!(true);
    value
}

fn decision(d: &Data) -> Value {
    approve(d, &finish(d, first(d)))
}

fn preserved(d: &Data) {
    unchanged(d);
    let audits:i64=d.owner.store_guard().unwrap().conn.query_row(
        "SELECT count(*) FROM audit_log WHERE policy='billing.subscription.account-rollover.v1'",[],|r|r.get(0)).unwrap();
    assert_eq!(audits, 0);
}

#[test]
fn r486_exact_account_renewal_uses_only_its_own_turns_and_never_moves_the_provider_deadline() {
    let (d, _) = data(1);
    let other = d
        .send("main", "budget.status", json!({"scopeKey":SCOPE}))
        .result
        .unwrap();
    let ready = finish(&d, first(&d));
    assert_eq!(ready["accountScope"], true);
    assert_eq!(ready["target"], json!({"runId":d.run}));
    let offer = &ready["boundary"];
    assert_eq!(offer["receipt"]["turns"], 1);
    assert_eq!(offer["receipt"]["reports"], 2);
    assert_eq!(offer["receipt"]["accounts"], 1);
    assert_eq!(offer["receipt"]["accountScope"], true);
    assert_eq!(offer["accounts"][0]["provider"], "claude-code");
    assert_ne!(offer["terms"]["resetAtMs"], d.next["cycleEndMs"]);
    let request = approve(&d, &ready);
    let closed = d.send("main", "budget.set", request.clone());
    assert!(closed.ok, "{closed:?}");
    let receipt = closed.result.unwrap();
    assert_eq!(receipt["scopeKey"], d.scope);
    assert_eq!(receipt["subscriptionRollover"], offer["receipt"]);
    assert_eq!(receipt["subscriptionBoundaryReview"], offer["review"]);
    assert_eq!(receipt["resetAtMs"], offer["terms"]["resetAtMs"]);
    assert_eq!(receipt["closedPeriods"][0]["closingSettledNano"], "10");
    assert!(!d.send("main", "budget.set", request).ok);
    assert_eq!(
        d.send("main", "budget.status", json!({"scopeKey":SCOPE}))
            .result
            .unwrap(),
        other
    );
    let saved: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='billing.subscription.account-rollover.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for private in [
        "verified-a",
        "proof-7",
        "monthly",
        "nativeSession",
        "identity",
        "signatureHex",
    ] {
        assert!(!saved.contains(private));
    }
    assert_eq!(
        serde_json::from_str::<Value>(&saved).unwrap()["receipt"],
        offer["receipt"]
    );
}

#[test]
fn r486_no_wildcard_run_ambiguous_reset_or_mixed_provider_may_borrow_an_account_review() {
    let (d, _) = data(1);
    let original = opening(&d);
    for scope in [
        format!("run:{}", d.run),
        SCOPE.to_string(),
        d.scope.replace("verified-a", "*"),
        d.scope.replace("claude-code", "*"),
        d.scope.replace("env:local", "env:*"),
        d.scope.replace("env:local", "env:foreign"),
        d.scope.replace(&format!("run:{}", d.run), "run:*"),
        d.scope.replace("reset:200", "reset:*"),
        d.scope.replace("reset:200", "reset:0200"),
        d.scope.replace("reset:200", "reset:none"),
        d.scope.replace("reset:200", "reset:-1"),
        d.scope.replace("reset:200", "reset:201"),
        d.scope.replace("claude-code", "codex"),
    ] {
        let mut bad = original.clone();
        bad["scopeKey"] = json!(scope);
        assert!(op(&d, bad).is_err(), "{scope}");
    }
    let mut wrong = original.clone();
    wrong["target"] = json!({"runId":"someone-else"});
    assert!(op(&d, wrong).is_err());
    let mut trigger = original;
    trigger["target"] = json!({"trigger":{"kind":"cron","id":"example","projectId":"project"}});
    assert!(op(&d, trigger).is_err());
    for kind in ["begin", "beginSources", "beginLocal"] {
        let mut action = opening(&d);
        action["type"] = json!(kind);
        if kind != "beginLocal" {
            action.as_object_mut().unwrap().remove("terms");
        }
        assert!(op(&d, action).is_err());
    }
    preserved(&d);
    let wildcard = Data::new();
    wildcard.pair();
    assert!(op(&wildcard, opening(&wildcard)).is_err());
    assert!(wildcard.send("main", "budget.set", wildcard.params()).ok);
}

#[test]
fn r486_requires_explicit_account_and_inheritance_consents_on_the_original_lease() {
    let (d, _) = data(1);
    let older = decision(&d);
    for cause in [
        "mode", "inherit", "decline", "ticket", "role", "scope", "limit", "quote", "alias",
        "missing",
    ] {
        let original = decision(&d);
        let mut changed = original.clone();
        match cause {
            "mode" => {
                changed["subscriptionBoundary"]
                    .as_object_mut()
                    .unwrap()
                    .remove("accountScope");
            }
            "inherit" => {
                changed.as_object_mut().unwrap().remove("inheritComposite");
            }
            "decline" => {
                changed["subscriptionBoundary"]["accountConsents"][0]["confirmed"] = json!(false)
            }
            "ticket" => {
                changed["subscriptionBoundary"]["accountConsents"][0] =
                    older["subscriptionBoundary"]["accountConsents"][0].clone()
            }
            "role" => changed["subscriptionBoundary"]["runId"] = json!("other"),
            "scope" => changed["scopeKey"] = json!(format!("run:{}", d.run)),
            "limit" => changed["limitNano"] = json!("1"),
            "quote" => {
                changed["subscriptionBoundary"]["localPeriod"]["resetAtMs"] =
                    d.next["cycleEndMs"].clone()
            }
            "alias" => {
                changed["subscriptionBoundary"]["accountConsents"][0]["accountAlias"] =
                    json!("f".repeat(16))
            }
            "missing" => changed["subscriptionBoundary"]["accountConsents"] = json!([]),
            _ => unreachable!(),
        }
        assert!(!d.send("main", "budget.set", changed).ok, "{cause}");
        assert!(!d.send("main", "budget.set", original).ok, "{cause}");
        preserved(&d);
    }
    let request = decision(&d);
    assert!(!d.send("viewer", "budget.set", request.clone()).ok);
    assert!(d.send("main", "budget.set", request).ok);
}

#[test]
fn r486_no_aggregate_until_all_account_charges_are_verified_and_the_entire_page_set_is_current() {
    let (d, _) = data(130);
    let begin = first(&d);
    assert_eq!(begin["turns"], 130);
    let page = step(&d, &begin).unwrap();
    assert_eq!(page["checked"], 16);
    assert!(page.get("boundary").is_none());
    assert_eq!(page["accountScope"], true);
    assert!(step(&d, &begin).is_err());
    unrelated(&d, "402");
    let result = finish(&d, page);
    assert_eq!(result["boundary"]["receipt"]["turns"], 130);
    assert_eq!(
        result["boundary"]["comparison"]["windows"][0]["throughReportNano"],
        "910"
    );
    let closed = d.send("main", "budget.set", approve(&d, &result));
    assert!(closed.ok, "{closed:?}");
    assert_eq!(
        closed.result.unwrap()["closedPeriods"][0]["closingSettledNano"],
        "1300"
    );
}

#[test]
fn r486_account_window_ownership_is_rechecked_for_every_historical_login() {
    let (d, id) = funded(false, true, Some("verified-a"));
    update(&d, 7);
    let before = first(&d);
    assert_eq!(step(&d, &before).unwrap()["status"], "absent");
    preserved(&d);
    attest(&d, &id, &d.f.identity());
    let now = decision(&d);
    let s = d.owner.store_guard().unwrap();
    assert_eq!(
        s.conn
            .execute(
                "UPDATE sessions SET native_session_ref='foreign' WHERE dispatch_id=?1",
                [&id]
            )
            .unwrap(),
        1
    );
    drop(s);
    assert!(!d.send("main", "budget.set", now).ok);
    preserved(&d);
}

#[test]
fn r486_corrections_relock_and_cancellation_revoke_the_exact_account_terms() {
    for cause in ["turn", "policy", "report", "pin", "vault", "cancel"] {
        let (d, id) = data(1);
        let original = decision(&d);
        match cause {
            "turn" => invoice(&d.owner, &d.f, &id, 2, 7),
            "policy" => d
                .owner
                .store_guard()
                .unwrap()
                .set_budget_policy(&d.scope, 110, Some(200), 133)
                .unwrap(),
            "report" => {
                let mut revision = d.next.clone();
                revision["revision"] = json!(2);
                d.install(&revision);
            }
            "pin" => d.f.pin(true),
            "vault" => {
                d.owner.on_vault_locked(now_ms()).unwrap();
                d.owner.on_vault_unlocked();
            }
            "cancel" => {
                op(&d,json!({"type":"cancel","ticket":original["subscriptionBoundary"]["batch"]["ticket"]})).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(!d.send("main", "budget.set", original).ok, "{cause}");
        preserved(&d);
    }
}

#[test]
fn r486_no_foreign_run_or_account_is_accepted_even_when_the_local_budget_row_exists() {
    let (d, dispatch) = data(1);
    let mut foreign = d.scope.replace("verified-a", "verified-b");
    for _ in 0..2 {
        let mut s = d.owner.store_guard().unwrap();
        s.set_budget_policy(&foreign, 100, Some(200), 101).unwrap();
        let changed=s.conn.execute("INSERT INTO budget_reservations
            (scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,settled_nano,state,reset_at_ms,warned_80,updated_at_ms)
            SELECT ?1,dispatch_id,turn_id,limit_nano,reserved_nano,settled_nano,state,reset_at_ms,warned_80,updated_at_ms
            FROM budget_reservations WHERE scope_key=?2 AND dispatch_id=?3",params![foreign,d.scope,dispatch]).unwrap();
        assert_eq!(changed, 1);
        drop(s);
        let mut proposal = opening(&d);
        proposal["scopeKey"] = json!(foreign);
        proposal["renewalReview"] = d
            .send("main", "budget.status", json!({"scopeKey":foreign}))
            .result
            .unwrap()["renewalReview"]
            .clone();
        let first = op(&d, proposal).unwrap();
        assert_eq!(step(&d, &first).unwrap()["status"], "absent");
        foreign = d.scope.replace("src:claude-code", "src:codex");
    }
    preserved(&d);
}

#[test]
fn r486_account_scope_never_raises_a_deadline_above_the_current_signed_period() {
    let (d, _) = data(1);
    let mut next = opening(&d);
    next["terms"]["resetAtMs"] = json!(d.next["cycleEndMs"].as_i64().unwrap() + 1);
    let progress = op(&d, next).unwrap();
    assert!(step(&d, &progress).is_err());
    preserved(&d);
    let mut exact = opening(&d);
    exact["terms"]["resetAtMs"] = d.next["cycleEndMs"].clone();
    let ready = finish(&d, op(&d, exact).unwrap());
    assert!(d.send("main", "budget.set", approve(&d, &ready)).ok);
}

#[test]
fn r486_composite_hold_stays_frozen_and_posts_only_to_the_original_account_cycle() {
    let (d, id) = data(1);
    d.owner
        .commit(|s| {
            s.reserve_budget_turn(&d.scope, &id, "account-held", Some(20), true, 104)?;
            s.record_reservation_request_link(
                &id,
                "account-held",
                Some("account-held"),
                Some("native-held"),
                Some("invoice-held"),
                104,
            )?;
            let mut bill = d.f.invoice(&id);
            bill["reservationTurnId"] = json!("account-held");
            bill["nativeTurn"] = json!("native-held");
            bill["receiptId"] = json!("invoice-held");
            bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
            bill["totalNano"] = json!("10");
            s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
            Ok(())
        })
        .unwrap();
    let mut prior = covered(d.previous.clone(), 14);
    prior["revision"] = json!(3);
    d.install(&prior);
    let mut missing = opening(&d);
    assert!(
        missing["terms"]
            .as_object_mut()
            .unwrap()
            .remove("carryReview")
            .is_some()
    );
    assert!(op(&d, missing).is_err());
    let mut declined = decision(&d);
    declined["subscriptionBoundary"]["carryConfirmed"] = json!(false);
    assert!(!d.send("main", "budget.set", declined).ok);
    preserved(&d);
    let result = d.send("main", "budget.set", decision(&d));
    assert!(result.ok, "{result:?}");
    let receipt = result.result.unwrap();
    assert_eq!(receipt["subscriptionRollover"]["held"], 1);
    assert_eq!(receipt["previousPeriodUnresolved"], true);
    assert_eq!(receipt["closedPeriods"][0]["closingReservedNano"], "20");
    d.owner
        .commit(|s| {
            assert!(
                s.reserve_budget_turn(&d.scope, "other", "turn-1", Some(1), true, now_ms())
                    .is_err()
            );
            s.settle_dispatch_budgets(&id, "unknown", now_ms())?;
            s.reconcile_dispatch_budgets_from_ledger(&id, now_ms())?;
            Ok(())
        })
        .unwrap();
    let updated = status(&d);
    assert_eq!(updated["previousPeriodUnresolved"], false);
    assert_eq!(updated["lateSettledCarryNano"], "10");
    assert_eq!(updated["closedPeriods"][0], receipt["closedPeriods"][0]);
}

#[test]
fn r486_approval_requires_the_local_desktop_and_is_idempotent_only_for_the_original_command() {
    let (d, _) = data(1);
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let mut foreign = human.clone();
    foreign.device_id = None;
    let mut message = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: uuid::Uuid::new_v4().to_string(),
        command: "budget.set".into(),
        params: decision(&d),
    };
    assert!(!d.owner.execute(&foreign, message.clone()).ok);
    preserved(&d);
    message.request_id = uuid::Uuid::new_v4().to_string();
    let receipt = d.owner.execute(&human, message.clone());
    assert!(receipt.ok, "{receipt:?}");
    let retry = d.owner.execute(&human, message.clone());
    assert!(retry.ok, "{retry:?}");
    assert_eq!(retry.result, receipt.result);
    message.request_id = uuid::Uuid::new_v4().to_string();
    assert!(!d.owner.execute(&human, message).ok);
    let count:i64=d.owner.store_guard().unwrap().conn.query_row(
        "SELECT COUNT(*) FROM audit_log WHERE policy='billing.subscription.account-rollover.v1'",[],|r|r.get(0)).unwrap();
    assert_eq!(count, 1);
}
