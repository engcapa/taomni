//! Pay every historical debit before excluding voluntary and expired
//! contributors. Keep the independent evidence of any absent members.
use super::*;

fn setup_group(count: usize, historical: bool, paid: usize) -> Joint {
    let mut f = source_periods(true, count, &[], &[(1, if historical { 300 } else { 200 })]);
    if historical {
        for payer in &f.payers[2..] {
            payer.settle(&f.d, 15, false)
        }
        f.advance();
    } else {
        for payer in &f.payers[paid..] {
            assert_eq!(f.d.owner.store_guard().unwrap().conn.execute(
                "UPDATE dispatches SET submission='prepared' WHERE id=?1 AND state='fenced' AND slot_held=0",
                [&payer.dispatch]
            ).unwrap(),1);
        }
    }
    for payer in &f.payers[2..paid] {
        payer.settle(&f.d, 15, historical)
    }
    f
}

fn proposal(f: &Joint, paid: usize, limit: u128) -> Value {
    let mut op = f.ask(limit);
    if paid == f.payers.len() {
        op["type"] = json!("recheckExpiredPayers");
    } else {
        op["type"] = json!("recheckExpiredRoster");
        op["retire"] = json!(if f.review == NEXT {
            "inactive"
        } else {
            "unused"
        });
    }
    let mut exits = f.payers[1..paid]
        .iter()
        .map(Payer::alias)
        .collect::<Vec<_>>();
    let mut voluntary = f.payers[2..paid]
        .iter()
        .map(Payer::alias)
        .collect::<Vec<_>>();
    exits.sort();
    voluntary.sort();
    op["previousAccounts"] = json!(f.payers.len());
    op["exitingAccounts"] = json!(exits);
    op["voluntaryPayers"] = json!(voluntary);
    op
}

fn authorize_group(f: &Joint, paid: usize, limit: u128) -> Value {
    let request = proposal(f, paid, limit);
    let view = inspect(&f.d, request.clone()).unwrap();
    assert_eq!(
        view["expiredPayers"],
        json!([{"accountAlias":f.payers[1].alias(),"resetAtMs":f.payers[1].reset()}])
    );
    let mut op = confirm(&view);
    for field in ["voluntaryPayers", "exitingAccounts"] {
        assert_eq!(view[field], request[field]);
        op[field] = request[field].clone();
    }
    op["previousAccounts"] = request["previousAccounts"].clone();
    op["retireExpiredPayers"] = json!(true);
    if paid < f.payers.len() {
        assert_eq!(view["combinedExit"], true);
        op["combinedExit"] = json!(true);
        op[if f.review == NEXT {
            "retireInactive"
        } else {
            "retireUnused"
        }] = json!(true);
    }
    op
}

#[test]
fn r1101_expired_and_voluntary_payers_keep_their_individual_balances_but_only_retained_capacity_can_fund()
 {
    for count in [3, 7] {
        let f = setup_group(count, false, count);
        let d = &f.d;
        let before = status(d);
        assert!(inspect(d, proposal(&f, count, 241)).is_err());
        assert_eq!(status(d), before);
        let confirmed = authorize_group(&f, count, 240);
        let rows = confirmed["consents"].as_array().unwrap();
        assert_eq!(rows.len(), count);
        assert_eq!(
            rows.iter().filter(|r| r["type"] == "leave").count(),
            count - 1
        );
        let result = renewal(d, confirmed.clone()).unwrap();
        assert_eq!(result["voluntaryPayers"], confirmed["voluntaryPayers"]);
        assert_eq!(result["exitingAccounts"], confirmed["exitingAccounts"]);
        assert_eq!(result["retireExpiredPayers"], true);
        assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(result["budget"]["limitNano"], "240");
        assert_eq!(
            result["budget"]["historicalSettledNano"],
            (23 + (count - 2) * 15).to_string()
        );
        assert!(renewal(d, confirmed).is_err());
        let mut s = d.owner.store_guard().unwrap();
        for (i, payer) in f.payers.iter().enumerate().skip(1) {
            let scope = payer.scope(&d.run);
            let personal = s.query_budget_status(&scope).unwrap();
            assert_eq!(personal.reset_at_ms, Some(payer.reset()));
            assert_eq!(personal.settled_nano, if i == 1 { "13" } else { "15" });
            assert_eq!(personal.reserved_nano, "0");
            assert!(
                reserve(
                    &mut s,
                    &d.scope,
                    &scope,
                    &format!("left-{i}"),
                    payer.identity.clone(),
                    &"a".repeat(64),
                    1
                )
                .is_err()
            );
        }
        let kept = &f.payers[0];
        reserve(
            &mut s,
            &d.scope,
            &kept.scope(&d.run),
            "kept",
            kept.identity.clone(),
            &"a".repeat(64),
            240,
        )
        .unwrap();
    }
}

#[test]
fn r1101_paid_exits_remain_distinct_from_other_original_owners_who_did_not_pay_this_period() {
    for historical in [false, true] {
        let f = setup_group(4, historical, 3);
        let kept = if historical { 230 } else { 240 };
        let op = authorize_group(&f, 3, kept);
        let rows = op["consents"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[3]["type"],
            if historical { "inactive" } else { "unused" }
        );
        assert_eq!(rows[3]["original"]["accountAlias"], f.payers[3].alias());
        assert_eq!(rows[3]["original"].get("earlier").is_some(), historical);
        assert_eq!(
            rows[0..3].iter().filter(|c| c["type"] == "leave").count(),
            2
        );
        let result = renewal(&f.d, op).unwrap();
        assert_eq!(result["combinedExit"], true);
        assert_eq!(result["voluntaryPayers"], json!([f.payers[2].alias()]));
        assert_eq!(
            result["budget"]["historicalSettledNano"],
            if historical { "91" } else { "38" }
        );
        assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
    }
}

fn valid_wire(operation: &Value) -> bool {
    serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
        json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":operation}}),
    ).is_ok()
}

#[test]
fn r1101_no_ambiguous_or_incomplete_departure_classes_can_enter_the_review() {
    let f = setup_group(5, false, 4);
    let before = status(&f.d);
    let original = proposal(&f, 4, 10);
    let [kept, elapsed, left, other, absent] = std::array::from_fn(|i| f.payers[i].alias());
    let mut backwards = original["voluntaryPayers"].clone();
    backwards.as_array_mut().unwrap().reverse();
    for bad in [
        Value::Null,
        json!([]),
        json!([kept]),
        json!([absent]),
        json!([elapsed]),
        json!([left]),
        json!([other, other]),
        backwards,
        original["exitingAccounts"].clone(),
    ] {
        let mut op = original.clone();
        op["voluntaryPayers"] = bad;
        if op["voluntaryPayers"].is_null() {
            assert!(!valid_wire(&op));
        } else {
            assert!(valid_wire(&op));
            assert!(inspect(&f.d, op).is_err());
        }
        assert_eq!(status(&f.d), before);
    }
    let mut omitted = original.clone();
    omitted.as_object_mut().unwrap().remove("voluntaryPayers");
    assert!(inspect(&f.d, omitted).is_err());
    let mut wrong = original.clone();
    wrong["type"] = json!("recheckMixed");
    assert!(!valid_wire(&wrong));
    assert_eq!(status(&f.d), before);
    let valid = authorize_group(&f, 4, 10);
    assert_eq!(valid["voluntaryPayers"], original["voluntaryPayers"]);
}

#[test]
fn r1101_each_exit_class_is_required_again_in_the_final_confirmation_and_cannot_be_replayed() {
    let f = setup_group(3, false, 3);
    let before = status(&f.d);
    for fault in 0..5 {
        let mut op = authorize_group(&f, 3, 80);
        match fault {
            0 => {
                op.as_object_mut().unwrap().remove("voluntaryPayers");
            }
            1 => op["voluntaryPayers"] = json!([f.payers[1].alias()]),
            2 => op["voluntaryPayers"] = Value::Null,
            3 => op["exitingAccounts"] = op["voluntaryPayers"].clone(),
            _ => {
                op.as_object_mut().unwrap().remove("retireExpiredPayers");
            }
        }
        if fault == 2 {
            assert!(!valid_wire(&op));
        } else {
            assert!(valid_wire(&op));
            assert!(renewal(&f.d, op).is_err());
        }
        assert_eq!(status(&f.d), before);
    }
    let valid = authorize_group(&f, 3, 80);
    assert!(renewal(&f.d, valid.clone()).is_ok());
    assert!(renewal(&f.d, valid).is_err());
}

#[test]
fn r1101_a_correction_to_the_voluntary_member_during_commit_rolls_back_all_members() {
    let f = setup_group(4, true, 3);
    let op = authorize_group(&f, 3, 120);
    let before = status(&f.d);
    f.d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER change_voluntary AFTER INSERT ON audit_log
        WHEN NEW.policy='budget.restricted.renewal.v1'
        BEGIN UPDATE budget_reservations SET settled_nano='11'
        WHERE dispatch_id='dispatch-c' AND turn_id='turn-2' AND state='settled'; END;",
        )
        .unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
    assert_eq!(
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT count(*) FROM budget_reservations
        WHERE dispatch_id='dispatch-c' AND turn_id='turn-2' AND settled_nano='15'",
                [],
                |r| r.get::<_, u32>(0),
            )
            .unwrap(),
        2
    );
}
