//! The payer whose personal limit elapsed and each absent owner are
//! separate identities. Preserve the subscription and each personal ledger.
use super::*;

fn roster(count: usize, history: bool, lapsed: bool) -> Joint {
    let close = if history { 300 } else { 200 };
    let mut deadlines = vec![(1, close)];
    if lapsed {
        deadlines.push((2, close + 1));
    }
    let mut f = source_periods(true, count, &[], &deadlines);
    if history {
        for p in &f.payers[2..] {
            p.settle(&f.d, 15, false);
        }
        f.advance_members(true);
    } else {
        let changed=f.d.owner.store_guard().unwrap().conn.execute(
            "UPDATE dispatches SET submission='prepared' WHERE id NOT IN ('dispatch-a','dispatch-b') AND state='fenced' AND slot_held=0",[]
        ).unwrap();
        assert_eq!(changed, count - 2);
    }
    f
}

fn discover(f: &Joint) -> Value {
    let mut op = f.open();
    op["type"] = json!("recheckExpiredRoster");
    op["previousAccounts"] = json!(f.payers.len());
    op
}
fn ask(f: &Joint, kind: &str, amount: u128) -> Value {
    let mut op = discover(f);
    op["terms"] = f.ask(amount)["terms"].clone();
    op["exitingAccounts"] = json!([f.payers[1].alias()]);
    op["retire"] = json!(kind);
    op
}
fn approve(f: &Joint, kind: &str, amount: u128) -> Value {
    let op = ask(f, kind, amount);
    let preview = inspect(&f.d, op.clone()).unwrap();
    assert_eq!(preview["combinedExit"], true);
    assert_eq!(preview["previousFunding"], f.review);
    assert_eq!(preview["exitingAccounts"], op["exitingAccounts"]);
    let mut consent = confirm(&preview);
    consent["previousAccounts"] = op["previousAccounts"].clone();
    consent["exitingAccounts"] = op["exitingAccounts"].clone();
    consent["combinedExit"] = json!(true);
    consent["retireExpiredPayers"] = json!(true);
    consent[match kind {
        "lapsed" => "retireLapsed",
        "inactive" => "retireInactive",
        "unused" => "retireUnused",
        _ => unreachable!(),
    }] = json!(true);
    consent
}

#[test]
fn r1011_classifies_absent_members_from_their_own_evidence_and_never_renews_expired_capacity() {
    for (kind, field, history, lapsed) in [
        ("unused", "unusedAccounts", false, false),
        ("inactive", "inactiveAccounts", true, false),
        ("lapsed", "lapsedAccounts", true, true),
        ("lapsed", "lapsedAccounts", false, true),
    ] {
        let f = roster(3, history, lapsed);
        let d = &f.d;
        let ev = done(d, read(d, discover(&f)).unwrap()).unwrap();
        let expired = &f.payers[1];
        let absent = &f.payers[2];
        assert_eq!(
            ev["expiredPayers"],
            json!([{"accountAlias":expired.alias(),"resetAtMs":expired.reset()}])
        );
        assert_eq!(ev[field].as_array().unwrap().len(), 1);
        assert_eq!(ev[field][0]["accountAlias"], absent.alias());
        assert_eq!(ev[field][0].get("earlier").is_some(), history);
        if lapsed {
            assert_eq!(ev[field][0]["lapsed"], true);
        }
        assert!(ev.get("exitingAccounts").is_none() && ev.get("combinedExit").is_none());
        let amount = if history { 230 } else { 240 };
        let before = status(d);
        assert!(inspect(d, ask(&f, kind, amount + 1)).is_err());
        assert_eq!(status(d), before);
        let op = approve(&f, kind, amount);
        let consents = op["consents"].as_array().unwrap();
        assert_eq!(consents.len(), 3);
        assert_eq!(consents[2]["type"], kind);
        assert_eq!(consents[2]["original"], ev[field][0]);
        let leaving = consents.iter().find(|p| p["type"] == "leave").unwrap();
        assert_eq!(leaving["accountAlias"], expired.alias());
        assert_eq!(leaving["settledNano"], "13");
        let reply = renewal(d, op.clone()).unwrap();
        assert_eq!(reply["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(reply["budget"]["limitNano"], amount.to_string());
        assert_eq!(
            reply["budget"]["historicalSettledNano"],
            if history { "61" } else { "23" }
        );
        assert_eq!(reply["combinedExit"], true);
        assert_eq!(reply["retireExpiredPayers"], true);
        assert_eq!(reply["exitingAccounts"], op["exitingAccounts"]);
        assert!(renewal(d, op).is_err());
        let mut s = d.owner.store_guard().unwrap();
        for retired in [expired, absent] {
            let cap = retired.scope(&d.run);
            assert!(
                reserve(
                    &mut s,
                    &d.scope,
                    &cap,
                    "retired",
                    retired.identity.clone(),
                    &"a".repeat(64),
                    1
                )
                .is_err()
            );
        }
        let remaining = &f.payers[0];
        reserve(
            &mut s,
            &d.scope,
            &remaining.scope(&d.run),
            "remaining",
            remaining.identity.clone(),
            &"a".repeat(64),
            amount,
        )
        .unwrap();
    }
}

#[test]
fn r1011_a_seven_member_decision_cannot_drop_displace_or_renew_a_missing_account() {
    let f = roster(7, false, true);
    let view = done(&f.d, read(&f.d, discover(&f)).unwrap()).unwrap();
    let entries = view["lapsedAccounts"].as_array().unwrap();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries.iter().filter(|r| r["lapsed"] == true).count(), 1);
    assert!(
        entries
            .windows(2)
            .all(|w| w[0]["accountAlias"].as_str() < w[1]["accountAlias"].as_str())
    );
    let op = approve(&f, "lapsed", 80);
    let before = status(&f.d);
    for i in 0..12 {
        let mut wrong = op.clone();
        match i {
            0 => {
                wrong.as_object_mut().unwrap().remove("combinedExit");
            }
            1 => {
                wrong.as_object_mut().unwrap().remove("retireExpiredPayers");
            }
            2 => {
                wrong.as_object_mut().unwrap().remove("retireLapsed");
            }
            3 => wrong["exitingAccounts"] = json!([f.payers[0].alias()]),
            4 => wrong["exitingAccounts"] = json!([f.payers[2].alias()]),
            5 => wrong["previousAccounts"] = json!(6),
            6 => wrong["consents"].as_array_mut().unwrap().swap(2, 4),
            7 => {
                wrong["consents"].as_array_mut().unwrap().pop();
            }
            8 => wrong["consents"][2]["original"]["accountAlias"] = json!(f.payers[1].alias()),
            9 => wrong["retireUnused"] = json!(true),
            10 => wrong["consents"][0]["remainingNano"] = json!("900"),
            _ => wrong["terms"]["limitNano"] = json!("81"),
        }
        assert!(renewal(&f.d, wrong).is_err(), "{i}");
    }
    assert_eq!(status(&f.d), before);
    assert!(renewal(&f.d, json!({"type":"cancel","ticket":op["ticket"]})).is_ok());
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1011_expiry_needs_both_kinds_of_departure_and_a_real_remaining_payer() {
    for f in [
        source_periods(true, 2, &[], &[(1, 200)]),
        source_periods(true, 3, &[], &[]),
        source_periods(true, 3, &[], &[(0, 200), (1, 200)]),
        source_periods(true, 3, &[], &[(2, 200)]),
        source_periods(false, 3, &[], &[(0, 200)]),
    ] {
        assert!(
            read(&f.d, discover(&f))
                .and_then(|page| done(&f.d, page))
                .is_err()
        );
        assert!(inspect(&f.d, ask(&f, "unused", 1)).is_err());
    }
    let f = roster(3, true, false);
    for kind in ["lapsed", "unused"] {
        assert!(inspect(&f.d, ask(&f, kind, 1)).is_err());
    }
    let original = ask(&f, "inactive", 10);
    let mut old = original.clone();
    old["type"] = json!("recheckMixed");
    assert!(inspect(&f.d, old).is_err());
    let mut paid = original.clone();
    paid["type"] = json!("recheckExpiredPayers");
    paid.as_object_mut().unwrap().remove("retire");
    assert!(inspect(&f.d, paid).is_err());
    for changed in [
        json!([]),
        json!([f.payers[0].alias()]),
        json!([f.payers[2].alias()]),
        json!([f.payers[1].alias(), f.payers[1].alias()]),
    ] {
        let mut candidate = original.clone();
        candidate["exitingAccounts"] = changed;
        assert!(inspect(&f.d, candidate).is_err());
    }
}

#[test]
fn r1011_either_ledger_or_its_original_dispatch_can_veto_the_combined_close() {
    for sql in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "UPDATE budget_reservations SET reserved_nano='12' WHERE scope_key LIKE 'acct:verified-b|%' AND state='settled'",
        "UPDATE budget_reservations SET limit_nano='149' WHERE scope_key LIKE 'acct:verified-c|%' AND state='policy'",
        "UPDATE dispatches SET submission='accepted' WHERE id='dispatch-c'",
    ] {
        let f = roster(3, false, false);
        let op = approve(&f, "unused", 20);
        assert_eq!(
            f.d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [])
                .unwrap(),
            1
        );
        let before = status(&f.d);
        assert!(renewal(&f.d, op).is_err(), "{sql}");
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1011_an_absent_historical_correction_in_the_writer_rolls_back_every_grant() {
    let f = roster(3, true, false);
    let op = approve(&f, "inactive", 75);
    let before = status(&f.d);
    f.d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER change_absent AFTER INSERT ON audit_log
         WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN UPDATE budget_reservations SET settled_nano='16'
         WHERE dispatch_id='dispatch-c' AND turn_id='turn-1' AND state='settled'; END;",
        )
        .unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
    let s = f.d.owner.store_guard().unwrap();
    let n: i64 = s
        .conn
        .query_row(
            "SELECT count(*) FROM budget_reservations WHERE dispatch_id='dispatch-c'
        AND turn_id='turn-1' AND settled_nano='15'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(n, 2);
}
