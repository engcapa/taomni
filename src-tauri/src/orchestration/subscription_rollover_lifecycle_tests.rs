//! Authority, cancellation, recovery and hold lifecycle regressions.
use super::*;

#[test]
fn r461_terms_locked_to_authorized_main_and_open_target_before_scanning() {
    let (d, _) = ready_data();
    let raw = run(&d);
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    let action = json!({"type":"periodScan","operation":raw});
    assert!(execute(&d.owner, "other", epoch, request(action.clone())).is_err());
    for (field, bad) in [
        ("expectedResetAtMs", json!(190)),
        ("resetAtMs", json!(200)),
        ("limitNano", json!("001")),
        ("limitNano", json!("0")),
        ("carryReview", json!("1".repeat(64))),
    ] {
        let mut start = raw.clone();
        start["terms"][field] = bad;
        assert!(op(&d, start).is_err(), "{field}");
    }
    let mut bad = action.clone();
    bad["operation"]["terms"]["carryReview"] = Value::Null;
    assert!(
        serde_json::from_value::<Request>(json!({"generation":"generation-a","action":bad}))
            .is_err()
    );
    d.owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(&d.owner, "main", epoch, request(action)).is_err());
    d.owner.on_vault_unlocked();
    unchanged(&d);
}

#[test]
fn r461_correction_with_identical_totals_revocation_or_cancel_requires_new_evidence() {
    for reason in [
        "report",
        "turn",
        "session",
        "pin",
        "cancel",
        "vault",
        "replacement",
        "policy",
    ] {
        let (d, id) = ready_data();
        let request = accepted(&d);
        match reason {
            "report" => {
                let mut new = d.next.clone();
                new["revision"] = json!(2);
                d.install(&new);
            }
            "turn" => invoice(&d.owner, &d.f, &id, 2, 7),
            "pin" => d.f.pin(true),
            "session" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE sessions SET native_session_ref='replacement' WHERE dispatch_id=?1",
                        [&id],
                    )
                    .unwrap();
            }
            "cancel" => {
                op(&d,json!({"type":"cancel","ticket":request["subscriptionBoundary"]["batch"]["ticket"]})).unwrap();
            }
            "vault" => {
                d.owner.on_vault_locked(now_ms()).unwrap();
                d.owner.on_vault_unlocked();
            }
            "replacement" => {
                begin_local(&d);
            }
            "policy" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .set_budget_policy(&d.scope, 60000, Some(200), 155)
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            !d.send("main", "budget.set", request.clone()).ok,
            "{reason}"
        );
        assert!(!d.send("main", "budget.set", request).ok);
        unchanged(&d);
        if !matches!(reason, "session" | "pin") {
            let success = d.send("main", "budget.set", accepted(&d));
            assert!(success.ok, "{reason} {success:?}");
        }
    }
}

#[test]
fn r461_real_multipage_run_rechecks_active_members_after_unrelated_commands() {
    let (d, _, other) = seed(129);
    update(&d, 903);
    other.pair(&d);
    let start = begin_local(&d);
    let first = step(&d, &start).unwrap();
    assert_eq!(first["checked"], 16);
    assert!(first.get("boundary").is_none());
    assert!(step(&d, &start).is_err());
    unrelated(&d, "450");
    let ready = finish(&d, first);
    assert_eq!(ready["boundary"]["receipt"]["turns"], 130);
    unrelated(&d, "451");
    let done = d.send("main", "budget.set", confirmation(&d, &ready));
    assert!(done.ok, "{done:?}");
    assert_eq!(done.result.unwrap()["historicalSettledNano"], "1310");
}

#[test]
fn r461_cron_and_webhook_keep_exact_occurrences_and_registration_after_original_archived() {
    for kind in ["cron", "webhook"] {
        let schedule = Schedule::new(kind);
        let d = &schedule.d;
        schedule.occur("verified-a");
        if kind == "cron" {
            // The fixture's 200 ms budget has only one valid minute slot.
            let view = op(d, action_for(d, json!({"trigger":schedule.target()}))).unwrap();
            assert_eq!(view["status"], "absent");
            assert!(view.get("ticket").is_none());
            unchanged(d);
            continue;
        }
        schedule.change("UPDATE runs SET state='settled' WHERE project_id='scheduled-project' AND state='active'");
        schedule.occur_until("verified-b", "test", 190);
        update(d, 7);
        let target = json!({"trigger":schedule.target()});
        let next = || finish(d, op(d, action_for(d, target.clone())).unwrap());
        let ready = next();
        assert_eq!(ready["boundary"]["comparison"]["occurrences"], 2);
        let mut wrong = confirmation(d, &ready);
        wrong["subscriptionBoundary"]["coverage"]["occurrences"] = json!(1);
        assert!(!d.send("main", "budget.set", wrong).ok);
        unchanged(d);
        let receipt = d.send("main", "budget.set", confirmation(d, &next()));
        assert!(receipt.ok, "{kind} {receipt:?}");
        assert_eq!(receipt.result.unwrap()["historicalSettledNano"], "20");
    }
}

#[test]
fn r461_signed_but_unreleased_hold_stays_frozen_and_charges_full_later_debit() {
    let (d, id) = ready_data();
    d.owner
        .commit(|s| {
            s.reserve_budget_turn(&d.scope, &id, "in-flight", Some(20), true, 104)?;
            s.record_reservation_request_link(
                &id,
                "in-flight",
                Some("in-flight"),
                Some("native-held"),
                Some("held"),
                104,
            )?;
            let mut bill = d.f.invoice(&id);
            bill["nativeTurn"] = json!("native-held");
            bill["reservationTurnId"] = json!("in-flight");
            bill["receiptId"] = json!("held");
            bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
            bill["totalNano"] = json!("10");
            s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
            Ok(())
        })
        .unwrap();
    let mut prior = covered(d.previous.clone(), 14);
    prior["revision"] = json!(3);
    d.install(&prior);
    let mut no_hold = run(&d);
    assert!(
        no_hold["terms"]
            .as_object_mut()
            .unwrap()
            .remove("carryReview")
            .is_some()
    );
    assert!(op(&d, no_hold).is_err());
    let mut confirm = accepted(&d);
    confirm["subscriptionBoundary"]
        .as_object_mut()
        .unwrap()
        .remove("carryConfirmed");
    assert!(!d.send("main", "budget.set", confirm).ok);
    unchanged(&d);
    let closed = d.send("main", "budget.set", accepted(&d));
    assert!(closed.ok, "{closed:?}");
    let receipt = closed.result.unwrap();
    assert_eq!(receipt["subscriptionRollover"]["held"], 1);
    assert_eq!(receipt["blocked"], true);
    assert_eq!(receipt["previousPeriodUnresolved"], true);
    assert_eq!(receipt["closedPeriods"][0]["closingReservedNano"], "20");
    d.owner
        .commit(|s| {
            assert!(
                s.reserve_budget_turn(&d.scope, "new", "turn-1", Some(1), true, now_ms())
                    .is_err()
            );
            s.settle_dispatch_budgets(&id, "unknown", now_ms())?;
            s.reconcile_dispatch_budgets_from_ledger(&id, now_ms())?;
            Ok(())
        })
        .unwrap();
    let after = status(&d);
    assert_eq!(after["lateSettledCarryNano"], "10");
    assert_eq!(after["historicalSettledNano"], "40");
    assert_eq!(after["previousPeriodUnresolved"], false);
    assert_eq!(after["closedPeriods"][0], receipt["closedPeriods"][0]);
}

#[test]
fn r461_restart_loses_an_uncommitted_approval_but_keeps_the_only_committed_receipt() {
    let (mut d, _) = ready_data();
    let profile = d._folder.path().canonicalize().unwrap().join("profile");
    let abandoned = accepted(&d);
    drop(d.owner);
    d.owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert!(!d.send("main", "budget.set", abandoned).ok);
    unchanged(&d);
    let approved = accepted(&d);
    let closed = d.send("main", "budget.set", approved.clone());
    assert!(closed.ok, "{closed:?}");
    let first = closed.result.unwrap();
    drop(d.owner);
    d.owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert!(!d.send("main", "budget.set", approved).ok);
    let current = status(&d);
    assert_eq!(current["closedPeriods"], first["closedPeriods"]);
    assert_eq!(current["renewalReview"], first["renewalReview"]);
    let count: i64 = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE policy='billing.subscription.local-rollover.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn r461_account_series_must_cover_every_gap_and_limit_is_for_the_full_chain() {
    for extra in [1, 29] {
        let (d, _, mut other) = seed(1);
        update(&d, 7);
        let mut end = 190;
        for index in 0..extra {
            let mut bridge = other.next.clone();
            bridge["reportId"] = json!(format!("intermediate-{index}"));
            bridge["cycleStartMs"] = json!(end);
            end += 1;
            bridge["cycleEndMs"] = json!(end);
            bridge["observedAtMs"] = json!(end);
            bridge["issuedAtMs"] = json!(end);
            d.install(&bridge);
        }
        other.next["cycleStartMs"] = json!(end);
        other.pair(&d);
        let progress = begin_local(&d);
        if extra == 1 {
            let ready = finish(&d, progress);
            assert_eq!(ready["boundary"]["receipt"]["reports"], 5);
            assert!(d.send("main", "budget.set", confirmation(&d, &ready)).ok);
        } else {
            assert!(step(&d, &progress).is_err());
            unchanged(&d);
        }
    }
}

#[test]
fn r461_old_metered_turn_or_mismatched_dollar_amount_is_visible_but_not_renewable() {
    for prior in [true, false] {
        let (d, id) = ready_data();
        {
            let s = d.owner.store_guard().unwrap();
            let changed=if prior {
                s.conn.execute(
                     "INSERT INTO budget_cycle_rollovers(scope_key,previous_reset_at_ms,next_reset_at_ms,
                        previous_limit_nano,previous_warned_80,closing_settled_nano,closing_late_carry_nano,
                        renewed_at_ms,renewed_by,closing_credit_nano)
                      VALUES(?1,110,200,'100',0,'0','0',112,'desktop-human','0')",
                     [&d.scope])
            }else{
                s.conn.execute(
                     "UPDATE budget_reservations SET settled_nano='9' WHERE scope_key=?1 AND dispatch_id=?2",
                     params![d.scope,id])
            }.unwrap();
            assert_eq!(changed, 1);
        }
        assert_eq!(complete(&d, open(&d))["status"], "compared");
        assert!(step(&d, &begin_local(&d)).is_err());
        d.original();
    }
}
