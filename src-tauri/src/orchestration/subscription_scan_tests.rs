use super::*;

fn extend(d: &Data, dispatch: &str, n: usize) {
    extend_with_account(d, dispatch, n, None);
}

fn extend_with_account(d: &Data, dispatch: &str, n: usize, account: Option<&str>) {
    // Reserve every turn, including a signed receipt and native turn link.
    // Reconcile once after staging just like the production batch writer.
    d.owner
        .commit(|s| {
            let session: String = s
                .conn
                .query_row(
                    "SELECT native_session_ref FROM sessions WHERE dispatch_id=?1",
                    [dispatch],
                    |r| r.get(0),
                )
                .unwrap();
            s.set_budget_policy(&d.scope, 50000, Some(200), 101)?;
            for index in 2..=n {
                let turn = format!("turn-{index:05}");
                let native = format!("native-{index}");
                let receipt = format!("bill-{index}");
                s.reserve_budget_turn(&d.scope, dispatch, &turn, Some(20), true, 104)?;
                if let Some(scope) = account {
                    s.reserve_budget_turn(scope, dispatch, &turn, Some(20), true, 104)?;
                }
                s.record_reservation_request_link(
                    dispatch,
                    &turn,
                    Some(&turn),
                    Some(&native),
                    Some(&receipt),
                    104,
                )?;
                let mut bill = d.f.invoice(dispatch);
                bill["reservationTurnId"] = json!(turn);
                bill["nativeSession"] = json!(session);
                bill["nativeTurn"] = json!(native);
                bill["receiptId"] = json!(receipt);
                bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
                bill["totalNano"] = json!("10");
                s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
            }
            // The original single-turn helper has already processed exit.
            // Append the remaining reservations through the same shutdown
            // transition. Late reconciliation must not consume live rows.
            assert_eq!(
                s.query_budget_status(&d.scope)?.reserved_nano,
                ((n - 1) * 20).to_string()
            );
            s.settle_dispatch_budgets(dispatch, "unknown", 110)?;
            assert_eq!(s.query_budget_status(&d.scope)?.reserved_nano, "0");
            s.reconcile_dispatch_budgets_from_ledger(dispatch, 111)?;
            assert_eq!(
                s.query_budget_status(&d.scope)?.settled_nano,
                (n * 10).to_string()
            );
            Ok(())
        })
        .unwrap();
}

fn op(d: &Data, operation: Value) -> Result<Value, OrchestrationError> {
    call(&d.owner, json!({"type":"periodScan","operation":operation}))
}

fn begin(d: &Data, target: Value) -> Value {
    let snapshot = d
        .send("main", "budget.status", json!({"scopeKey":d.scope}))
        .result
        .unwrap();
    op(
        d,
        json!({"type":"begin","scopeKey":d.scope,"target":target,
        "renewalReview":snapshot["renewalReview"]}),
    )
    .unwrap()
}

fn progress(d: &Data) -> Value {
    begin(d, json!({"runId":d.run}))
}

fn step(d: &Data, value: &Value) -> Result<Value, OrchestrationError> {
    op(
        d,
        json!({"type":"advance","ticket":value["ticket"],"checked":value["checked"]}),
    )
}

fn finish(d: &Data, mut current: Value) -> Value {
    assert_eq!(current["status"], "scanning");
    let ticket = current["ticket"].clone();
    let total = current["turns"].as_u64().unwrap();
    for _ in 0..64 {
        assert!(current.get("boundary").is_none());
        assert!(current.get("review").is_none());
        let prior = current["checked"].as_u64().unwrap();
        let next = step(d, &current).unwrap();
        assert_eq!(next["ticket"], ticket);
        assert_eq!(next["turns"], total);
        let expected = (prior + 16).min(total);
        assert_eq!(next["checked"], expected);
        if expected == total {
            assert_eq!(next["status"], "ready");
            assert!(next["boundary"]["review"].is_string());
            return next;
        }
        assert_eq!(next["status"], "scanning");
        current = next;
    }
    panic!("period scan did not terminate");
}

fn params(d: &Data, view: &Value) -> Value {
    let offer = &view["boundary"];
    let mut decision = view["target"].clone();
    decision["batch"] = json!({"ticket":view["ticket"],"turns":view["turns"]});
    decision["review"] = offer["review"].clone();
    decision["confirmed"] = json!(true);
    for key in ["coverage", "accounts"] {
        if let Some(v) = offer.get(key) {
            decision[key] = v.clone();
        }
    }
    json!({"scopeKey":d.scope,"limitNano":"49","renewExpectedResetAtMs":200,
        "resetAtMs":offer["endMs"],"renewalReview":view["renewalReview"],"subscriptionBoundary":decision})
}

fn unrelated(d: &Data, limit: &str) {
    let result = d.send(
        "main",
        "budget.set",
        json!({"scopeKey":"source:codex","limitNano":limit}),
    );
    assert!(result.ok, "{result:?}");
}

#[test]
fn r331_paged_run_uses_real_budget_commands_after_unrelated_writes_and_has_no_partial_dates() {
    let (d, id) = direct(false, true);
    extend(&d, &id, 131);
    assert!(d.offer()["boundary"].is_null());
    let started = progress(&d);
    assert_eq!(started["checked"], 0);
    assert_eq!(started["turns"], 131);
    assert_eq!(started["limit"], 1024);
    let first = step(&d, &started).unwrap();
    assert_eq!(first["checked"], 16);
    assert!(step(&d, &started).is_err());
    unrelated(&d, "901");
    let ready = finish(&d, first);
    let p = params(&d, &ready);
    assert!(!d.send("detached", "budget.set", p.clone()).ok);
    unrelated(&d, "902");
    d.original();
    let result = d.send("main", "budget.set", p.clone());
    assert!(result.ok, "{result:?}");
    let receipt = result.result.unwrap();
    assert_eq!(receipt["resetAtMs"], d.next["cycleEndMs"]);
    assert_eq!(receipt["historicalSettledNano"], "1310");
    assert_eq!(
        receipt["subscriptionBoundaryReview"],
        ready["boundary"]["review"]
    );
    assert!(!d.send("main", "budget.set", p).ok);
    let s = d.owner.store_guard().unwrap();
    assert_eq!(
        s.query_budget_status("source:codex").unwrap().limit_nano,
        "902"
    );
    let raw: String = s
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='billing.subscription.boundary.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap()["verifiedTurns"],
        131
    );
    assert!(!raw.contains("verified-a") && !raw.contains("native-"));
}

#[test]
fn r331_no_cursor_reuse_after_cancel_vault_or_budget_change_and_refresh_can_restart() {
    let (d, id) = direct(false, true);
    extend(&d, &id, 129);
    let a = progress(&d);
    let b = step(&d, &a).unwrap();
    let cancelled = op(&d, json!({"type":"cancel","ticket":b["ticket"]})).unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert!(step(&d, &b).is_err());
    let c = progress(&d);
    let fresh = progress(&d);
    assert!(step(&d, &c).is_err());
    let first = step(&d, &fresh).unwrap();
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(step(&d, &first).is_err());
    let next = progress(&d);
    d.f.pin(true);
    assert!(step(&d, &next).is_err());
    d.f.pin(false);
    let resumed = progress(&d);
    let current = step(&d, &resumed).unwrap();
    d.owner
        .store_guard()
        .unwrap()
        .set_budget_policy(&d.scope, 55000, Some(200), 115)
        .unwrap();
    assert!(step(&d, &current).is_err());
    d.original();
    let ready = finish(&d, progress(&d));
    let mut bad = params(&d, &ready);
    bad["subscriptionBoundary"]["batch"]["turns"] = json!(128);
    assert!(!d.send("main", "budget.set", bad).ok);
    assert!(!d.send("main", "budget.set", params(&d, &ready)).ok);
    d.original();
}

#[test]
fn r331_funded_webhook_counts_and_receipt_reattribution_are_checked_after_approval() {
    let schedule = Schedule::new("webhook");
    let actual = schedule.occur("verified-a");
    let d = &schedule.d;
    let dispatch: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT d.id FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1",
            [&actual],
            |r| r.get(0),
        )
        .unwrap();
    extend(d, &dispatch, 129);
    let target = json!({"trigger":schedule.target()});
    let offer = finish(d, begin(d, target.clone()));
    assert_eq!(
        offer["boundary"]["coverage"],
        json!({"occurrences":1,"turns":129})
    );
    schedule.change("UPDATE webhook_deliveries SET state='blocked_budget'");
    assert!(!d.send("main", "budget.set", params(d, &offer)).ok);
    d.original();
    schedule.change("UPDATE webhook_deliveries SET state='fired'");
    let fresh = finish(d, begin(d, target));
    let p = params(d, &fresh);
    let approved = d.send("main", "budget.set", p);
    assert!(approved.ok, "{approved:?}");
    assert_eq!(approved.result.unwrap()["historicalSettledNano"], "1290");
}

#[test]
fn r331_explicit_limits_and_legacy_clients_never_issue_an_aggregate_for_a_subset() {
    let (d, id) = direct(false, true);
    assert_eq!(progress(&d)["status"], "standard");
    let add_rows = |first: i64, last: i64| {
        d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "WITH RECURSIVE n(i) AS (SELECT ?3 UNION ALL SELECT i+1 FROM n WHERE i<?4)
             INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,
               reserved_nano,settled_nano,state,reset_at_ms,updated_at_ms)
             SELECT ?1,?2,'unbilled-'||i,'100','1','0','settled',200,110 FROM n",
                params![d.scope, id, first, last],
            )
            .unwrap();
    };
    add_rows(2, 128);
    let small = progress(&d);
    assert_eq!(small["status"], "standard");
    assert_eq!(small["turns"], 128);
    add_rows(129, 1024);
    let at_limit = progress(&d);
    assert_eq!(at_limit["turns"], 1024);
    let absent = step(&d, &at_limit).unwrap();
    assert_eq!(absent["status"], "absent");
    assert!(absent.get("boundary").is_none() && absent.get("ticket").is_none());
    add_rows(1025, 1025);
    let excessive = progress(&d);
    assert_eq!(excessive["status"], "limit");
    assert_eq!(excessive["turns"], 1025);
    assert!(excessive.get("boundary").is_none() && excessive.get("ticket").is_none());
    d.original();
}

#[test]
fn r331_last_missing_turn_after_eight_complete_pages_discards_the_whole_offer() {
    let (d, id) = direct(false, true);
    extend(&d, &id, 128);
    d.owner
        .store_guard()
        .unwrap()
        .reserve_budget_turn(&d.scope, &id, "zz-unconfirmed", Some(20), true, 115)
        .unwrap();
    let mut current = progress(&d);
    for checked in (16..=128).step_by(16) {
        current = step(&d, &current).unwrap();
        assert_eq!(current["status"], "scanning");
        assert_eq!(current["checked"], checked);
        assert!(current.get("boundary").is_none());
    }
    let refused = step(&d, &current).unwrap();
    assert_eq!(refused["status"], "absent");
    assert!(refused.get("boundary").is_none());
    assert!(step(&d, &current).is_err());
    d.original();
}

#[test]
fn r331_write_between_preflight_and_atomic_admission_cannot_reuse_verified_dates() {
    let (d, id) = direct(false, true);
    extend(&d, &id, 129);
    let ready = finish(&d, progress(&d));
    let p = params(&d, &ready);
    let epoch = d.owner.capture_request_epoch("budget.set").unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let request = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: uuid::Uuid::new_v4().to_string(),
        command: "budget.set".into(),
        params: p.clone(),
    };
    let pending = d
        .owner
        .period_scans
        .prepare(&d.owner, &actor, &request, epoch)
        .unwrap();
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE sessions SET native_session_ref='replaced' WHERE dispatch_id=?1",
            [&id],
        )
        .unwrap();
    d.owner
        .commit(|s| {
            assert!(pending.admit(&d.owner, s).is_none());
            Ok(())
        })
        .unwrap();
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
}

#[path = "subscription_source_tests.rs"]
mod source_tests;
