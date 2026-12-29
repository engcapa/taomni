//! Real signed inputs and the production budget status and balance commands.
//! No network, provider process, real wallet or clock changes.
use super::*;
#[path = "subscription_rollover_tests.rs"]
mod rollover_tests;

fn action(operation: Value) -> Value {
    json!({"type":"periodWindows","operation":operation})
}

fn send(d: &Data, op: Value) -> Result<Value, OrchestrationError> {
    call(&d.owner, action(op))
}

fn launch(d: &Data, target: Value) -> Value {
    let status = d
        .send("main", "budget.status", json!({"scopeKey":d.scope}))
        .result
        .unwrap();
    json!({"type":"begin","target":target,"scopeKey":d.scope,"renewalReview":status["renewalReview"]})
}

fn open(d: &Data) -> Value {
    send(d, launch(d, json!({"runId":d.run}))).unwrap()
}

fn forward(d: &Data, progress: &Value) -> Result<Value, OrchestrationError> {
    send(
        d,
        json!({"type":"advance","ticket":progress["ticket"],"checked":progress["checked"]}),
    )
}

fn complete(d: &Data, mut progress: Value) -> Value {
    for _ in 0..64 {
        assert_eq!(progress["status"], "scanning");
        assert!(progress.get("comparison").is_none());
        assert!(progress.get("boundary").is_none());
        let next = forward(d, &progress).unwrap();
        if next["status"] != "scanning" {
            return next;
        }
        assert_eq!(next["ticket"], progress["ticket"]);
        assert_eq!(
            next["checked"].as_u64().unwrap(),
            progress["checked"].as_u64().unwrap() + 16
        );
        progress = next;
    }
    panic!("unbounded comparison")
}

fn staggered(d: &Data, provider: &str, issuer: &str, label: &str) -> Another {
    let mut other = add(d, provider, label, issuer);
    for v in [&mut other.prior, &mut other.bill] {
        v["cycleStartMs"] = json!(99);
        v["cycleEndMs"] = json!(190);
    }
    other.prior["observedAtMs"] = json!(109);
    other
}

#[test]
fn r411_asynchronous_accounts_keep_issuer_currency_and_utc_time_without_a_joint_date() {
    for (provider, issuer, account) in [
        ("codex", "other", "verified-b"),
        ("claude-code", "test", "verified-b"),
        ("claude-code", "other", "verified-a"),
    ] {
        let (d, id) = direct(false, true);
        attest(&d, &id, &d.f.identity());
        let second = staggered(&d, provider, issuer, account);
        second.settle(&d).unwrap();
        // No consecutive pair is required to compare one signed window.
        d.install(&second.prior);
        assert!(lookup(&d).unwrap()["boundary"].is_null());
        assert_eq!(step(&d, &scan(&d)).unwrap()["status"], "absent");
        let view = complete(&d, open(&d));
        assert_eq!(view["status"], "compared");
        assert_eq!(view["resetAtMs"], 200);
        assert_eq!(view["turns"], 2);
        assert!(view.get("boundary").is_none());
        let detail = &view["comparison"];
        assert_eq!(detail["accounts"], 2);
        assert!(detail["occurrences"].is_null());
        let rows = detail["windows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0]["accountAlias"].as_str() < rows[1]["accountAlias"].as_str());
        let usd = rows.iter().find(|r| r["currency"] == "USD").unwrap();
        let eur = rows.iter().find(|r| r["currency"] == "EUR").unwrap();
        assert_eq!(usd["startMs"], 100);
        assert_eq!(usd["endMs"], 200);
        assert_eq!(usd["throughReportNano"], "0");
        assert_eq!(usd["afterReportNano"], "7");
        assert_eq!(usd["comparison"], "reportHigher");
        assert_eq!(usd["differenceNano"], "6");
        assert_eq!(eur["provider"], provider);
        assert_eq!(eur["startMs"], 99);
        assert_eq!(eur["endMs"], 190);
        assert_eq!(eur["observedAtMs"], 109);
        assert_eq!(eur["throughReportNano"], "7");
        assert_eq!(eur["afterReportNano"], "0");
        assert_eq!(eur["comparison"], "scopeHigher");
        assert_eq!(eur["differenceNano"], "1");
        for row in rows {
            assert_eq!(row["grossNano"], "25");
            assert_eq!(row["discountNano"], "8");
            assert_eq!(row["netNano"], "10");
            assert_eq!(row["turns"], 1);
            assert_eq!(row["held"], 0);
        }
        let projected = detail.to_string();
        for raw in [
            "verified-",
            "test-issuer",
            "proof-",
            "receipt-",
            "native-",
            "reportId",
            "signatureHex",
            "dispatchId",
            "usdSettlement",
            "review",
            "confirmed",
        ] {
            assert!(!projected.contains(raw), "{raw}");
        }
        d.original();
        let status = d
            .owner
            .store_guard()
            .unwrap()
            .query_budget_status(&d.scope)
            .unwrap();
        assert_eq!(status.settled_nano, "30");
    }
}

#[test]
fn r411_same_account_crossing_the_reset_keeps_both_windows_and_the_unreleased_hold() {
    let (d, id) = direct(false, true);
    attest(&d, &id, &d.f.identity());
    d.owner
        .commit(|s| {
            s.reserve_budget_turn(&d.scope, &id, "during", Some(20), true, 150)?;
            s.record_reservation_request_link(
                &id,
                "during",
                Some("during"),
                Some("native-later"),
                Some("later"),
                150,
            )?;
            let mut bill = d.f.invoice(&id);
            bill["nativeTurn"] = json!("native-later");
            bill["reservationTurnId"] = json!("during");
            bill["receiptId"] = json!("later");
            bill["cycleStartMs"] = d.next["cycleStartMs"].clone();
            bill["cycleEndMs"] = d.next["cycleEndMs"].clone();
            bill["meteredAtMs"] = json!(205);
            bill["issuedAtMs"] = json!(212);
            bill["subscription"] = json!({"planId":"monthly","coveredNano":"6"});
            bill["totalNano"] = json!("11");
            s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 214)?;
            Ok(())
        })
        .unwrap();
    let ready = complete(&d, open(&d));
    assert_eq!(ready["comparison"]["accounts"], 1);
    let rows = ready["comparison"]["windows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["accountAlias"], rows[1]["accountAlias"]);
    assert_eq!(rows[0]["endMs"], rows[1]["startMs"]);
    assert_eq!(rows[0]["held"], 0);
    assert_eq!(rows[0]["afterReset"], 0);
    assert_eq!(rows[1]["held"], 1);
    assert_eq!(rows[1]["afterReset"], 1);
    assert_eq!(rows[1]["throughReportNano"], "6");
    assert_eq!(rows[1]["comparison"], "equal");
    assert_eq!(rows[1]["differenceNano"], "0");
    assert_eq!(rows[1]["netNano"], "11");
    assert!(lookup(&d).unwrap()["boundary"].is_null());
    d.original();
    let status = d
        .owner
        .store_guard()
        .unwrap()
        .query_budget_status(&d.scope)
        .unwrap();
    assert_eq!(status.reserved_nano, "20");
    assert_eq!(status.settled_nano, "10");
}

#[test]
fn r411_no_partial_projection_on_untrusted_missing_or_ambiguous_report() {
    for change in [
        "missing",
        "wrong-end",
        "currency",
        "wrong-plan",
        "repeated-id",
        "no-witness",
        "identity",
    ] {
        let (d, id) = direct(false, true);
        if change != "no-witness" {
            attest(&d, &id, &d.f.identity());
        }
        let mut second = staggered(&d, "codex", "second", "verified-b");
        second.settle(&d).unwrap();
        match change {
            "wrong-end" => second.prior["cycleEndMs"] = json!(191),
            "currency" => second.prior["currency"] = json!("USD"),
            "wrong-plan" => second.prior["planId"] = json!("yearly"),
            "repeated-id" => second.prior["reportId"] = d.previous["reportId"].clone(),
            "identity" => second.prior["observedAtMs"] = json!(105),
            _ => {}
        }
        if change != "missing" {
            d.install(&second.prior);
        }
        if change == "identity" {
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
        let first = open(&d);
        let response = forward(&d, &first);
        if let Ok(view) = response {
            assert_eq!(view["status"], "absent", "{change}");
            assert!(view.get("comparison").is_none() && view.get("ticket").is_none());
        }
        assert!(forward(&d, &first).is_err());
        d.original();
    }
}

#[test]
fn r411_inspection_ticket_cannot_renew_or_cancel_the_existing_approval() {
    let (d, _) = mixed("codex", "other", 1);
    let date = finish(&d, scan(&d));
    let compare = open(&d);
    let mut fake = approve(&d, &date);
    fake["subscriptionBoundary"]["batch"]["ticket"] = compare["ticket"].clone();
    assert!(!d.send("main", "budget.set", fake).ok);
    assert!(op(&d, json!({"type":"cancel","ticket":compare["ticket"]})).is_err());
    assert!(send(&d, json!({"type":"cancel","ticket":date["ticket"]})).is_err());
    let read = complete(&d, compare);
    assert_eq!(read["status"], "compared");
    assert!(forward(&d, &read).is_err());
    let mut fake = approve(&d, &date);
    fake["subscriptionBoundary"]["batch"]["ticket"] = read["ticket"].clone();
    assert!(!d.send("main", "budget.set", fake).ok);
    d.original();
    let result = d.send("main", "budget.set", approve(&d, &date));
    assert!(result.ok, "{result:?}");
}

#[test]
fn r411_page_limit_recheck_and_no_partial_rows_across_unrelated_activity() {
    let (d, id) = direct(false, true);
    extend(&d, &id, 129);
    attest(&d, &id, &d.f.identity());
    let start = open(&d);
    assert_eq!(start["turns"], 129);
    let first = forward(&d, &start).unwrap();
    assert_eq!(first["checked"], 16);
    assert!(first.get("comparison").is_none());
    assert!(forward(&d, &start).is_err());
    unrelated(&d, "203");
    let final_view = complete(&d, first);
    let row = &final_view["comparison"]["windows"][0];
    assert_eq!(row["turns"], 129);
    assert_eq!(row["newer"], 129);
    assert_eq!(row["afterReportNano"], "903");
    assert_eq!(row["netNano"], "1290");
    assert_eq!(row["held"], 0);
    d.original();
}

#[test]
fn r411_new_report_correction_authority_lock_or_cancel_invalidates_review_in_flight() {
    for variant in ["report", "turn", "trust", "vault", "cancel", "scope"] {
        let (d, id) = direct(false, true);
        extend(&d, &id, 17);
        attest(&d, &id, &d.f.identity());
        let first = forward(&d, &open(&d)).unwrap();
        assert_eq!(first["checked"], 16);
        match variant {
            "report" => {
                let mut update = d.previous.clone();
                update["revision"] = json!(2);
                d.install(&update);
            }
            "turn" => {
                // The first page has already read this zero-padded key.
                // Leave visible amounts unchanged and correct its revision.
                let mut bill = d.f.invoice(&id);
                bill["revision"] = json!(2);
                bill["reservationTurnId"] = json!("turn-00002");
                bill["nativeTurn"] = json!("native-2");
                bill["receiptId"] = json!("bill-2");
                bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
                bill["totalNano"] = json!("10");
                d.owner
                    .store_guard()
                    .unwrap()
                    .import_statement(
                        &AuthenticatedPrincipal::desktop_human("main", 112),
                        &json!({"statement":d.f.sign(trust::INVOICE_DOMAIN,&bill)}),
                        false,
                        112,
                    )
                    .unwrap();
            }
            "trust" => d.f.pin(true),
            "vault" => {
                d.owner.on_vault_locked(now_ms()).unwrap();
                d.owner.on_vault_unlocked();
            }
            "cancel" => {
                let stopped = send(&d, json!({"type":"cancel","ticket":first["ticket"]})).unwrap();
                assert_eq!(stopped["status"], "cancelled");
            }
            "scope" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .set_budget_policy(&d.scope, 60000, Some(200), 155)
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(forward(&d, &first).is_err(), "{variant}");
        assert!(forward(&d, &first).is_err());
        d.original();
    }
}

#[test]
fn r411_requires_authorized_main_profile_and_the_exact_live_budget_target() {
    let (d, id) = direct(false, true);
    attest(&d, &id, &d.f.identity());
    let start = launch(&d, json!({"runId":d.run}));
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    assert!(execute(&d.owner, "other", epoch, request(action(start.clone()))).is_err());
    let stale =
        serde_json::from_value(json!({"generation":"other","action":action(start.clone())}))
            .unwrap();
    assert!(execute(&d.owner, "main", epoch, stale).is_err());
    let mut invalid = start.clone();
    invalid["scopeKey"] = json!("run:someone-else");
    assert!(send(&d, invalid).is_err());
    let mut invalid = start.clone();
    invalid["renewalReview"] = json!("0".repeat(64));
    assert!(send(&d, invalid).is_err());
    let mut invalid = start.clone();
    invalid["target"]["trigger"] = json!({"id":"mix","kind":"webhook","projectId":"project"});
    assert!(
        serde_json::from_value::<Request>(
            json!({"generation":"generation-a","action":action(invalid)})
        )
        .is_err()
    );
    d.owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(&d.owner, "main", epoch, request(action(start))).is_err());
    d.owner.on_vault_unlocked();
    d.original();
}

#[test]
fn r411_actual_trigger_occurrences_preserve_scope_without_a_shared_date() {
    for kind in ["cron", "webhook"] {
        let schedule = Schedule::new(kind);
        let d = &schedule.d;
        let target = json!({"trigger":schedule.target()});
        assert_eq!(
            send(d, launch(d, target.clone())).unwrap()["status"],
            "absent"
        );
        schedule.occur("verified-a");
        let first = send(d, launch(d, target.clone())).unwrap();
        let view = complete(d, first);
        assert_eq!(view["comparison"]["occurrences"], 1);
        assert_eq!(view["comparison"]["windows"][0]["turns"], 1);
        assert!(send(d, launch(d, json!({"runId":d.run}))).is_err());
        let pending = send(d, launch(d, target)).unwrap();
        if kind == "webhook" {
            schedule.change("UPDATE webhook_deliveries SET state='blocked_budget'");
        } else {
            schedule.change("UPDATE automation_triggers SET config_json=json_set(config_json,'$.leadAgent','Codex')");
        }
        let result = forward(d, &pending);
        assert!(!result.is_ok_and(|v| v["status"] == "compared"));
        d.original();
    }
}

#[test]
fn r411_unmatched_settlement_is_separate_from_a_hold_and_inspection_never_rewrites_it() {
    let (d, id) = direct(false, true);
    attest(&d, &id, &d.f.identity());
    let n=d.owner.store_guard().unwrap().conn.execute(
        "UPDATE budget_reservations SET settled_nano='9' WHERE dispatch_id=?1 AND scope_key=?2 AND state='settled'",
        params![id,d.scope]
    ).unwrap();
    assert_eq!(n, 1);
    let view = complete(&d, open(&d));
    let row = &view["comparison"]["windows"][0];
    assert_eq!(row["unmatched"], 1);
    assert_eq!(row["held"], 0);
    assert_eq!(row["netNano"], "10");
    d.original();
    let status = d
        .owner
        .store_guard()
        .unwrap()
        .query_budget_status(&d.scope)
        .unwrap();
    assert_eq!(status.settled_nano, "9");
}

#[test]
fn r411_thirty_third_signed_window_cannot_return_the_first_thirty_two() {
    let (d, id) = direct(false, true);
    attest(&d, &id, &d.f.identity());
    d.owner
        .store_guard()
        .unwrap()
        .set_budget_policy(&d.scope, 50000, Some(200), 101)
        .unwrap();
    for i in 1..=32 {
        let label = format!("service-{i:02}");
        let turn = format!("scope-{i:02}");
        let mut cycle = d.previous.clone();
        cycle["planId"] = json!(label);
        cycle["reportId"] = json!(format!("report-service-{i:02}"));
        d.install(&cycle);
        d.owner
            .commit(|s| {
                let native = format!("native-window-{i}");
                let receipt = format!("receipt-window-{i}");
                s.reserve_budget_turn(&d.scope, &id, &turn, Some(20), true, 104)?;
                s.record_reservation_request_link(
                    &id,
                    &turn,
                    Some(&turn),
                    Some(&native),
                    Some(&receipt),
                    104,
                )?;
                let mut bill = d.f.invoice(&id);
                bill["reservationTurnId"] = json!(turn);
                bill["receiptId"] = json!(receipt);
                bill["nativeTurn"] = json!(native);
                bill["subscription"] = json!({"planId":label,"coveredNano":"7"});
                bill["totalNano"] = json!("10");
                s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
                Ok(())
            })
            .unwrap();
        if i == 31 {
            let full = complete(&d, open(&d));
            assert_eq!(full["comparison"]["windows"].as_array().unwrap().len(), 32);
        }
    }
    let denied = complete(&d, open(&d));
    assert_eq!(denied["status"], "absent");
    assert_eq!(denied["turns"], 33);
    assert!(denied.get("comparison").is_none() && denied.get("ticket").is_none());
    d.original();
}
