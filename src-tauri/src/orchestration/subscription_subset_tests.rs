//! Per-member exits require complete paid closing evidence. Use only
//! disposable SQLite data and the existing local statement test fixtures.
use super::*;

fn proposal(f: &Joint, index: usize, amount: u128) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("recheckSubset");
    op["exitingAccounts"] = json!([f.payers[index].alias()]);
    op
}

fn decision(f: &Joint, index: usize, amount: u128) -> Value {
    let view = inspect(&f.d, proposal(f, index, amount)).unwrap();
    let mut op = confirm(&view);
    assert_eq!(view["exitingAccounts"], json!([f.payers[index].alias()]));
    op["previousAccounts"] = json!(2);
    op["exitingAccounts"] = view["exitingAccounts"].clone();
    op
}

fn decodes(operation: Value) -> bool {
    serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
        json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":operation}}),
    ).is_ok()
}

#[test]
fn r851_keeps_each_paid_history_but_grants_only_the_selected_remaining_balance() {
    for exit in 0..2 {
        let f = joint(true);
        let d = &f.d;
        let available = [237, 240][exit];
        let before = status(d);
        assert!(inspect(d, proposal(&f, exit, available + 1)).is_err());
        assert_eq!(status(d), before);
        let action = decision(&f, exit, available);
        let leaving = &f.payers[exit];
        let staying = &f.payers[1 - exit];
        let list = action["consents"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        let row = list
            .iter()
            .find(|a| a["accountAlias"] == leaving.alias())
            .unwrap();
        assert_eq!(row["type"], "leave");
        assert_eq!(row["remainingNano"], ["240", "237"][exit]);
        assert_eq!(row["earlierNano"], "0");
        assert_eq!(row["earlierTurns"], 0);
        assert_eq!(row["earlierPeriods"], 0);
        let receipt = renewal(d, action.clone()).unwrap();
        assert_eq!(receipt["previousAccounts"], 2);
        assert_eq!(receipt["exitingAccounts"], action["exitingAccounts"]);
        assert_eq!(receipt["consents"], action["consents"]);
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(receipt["budget"]["historicalSettledNano"], "23");
        assert!(renewal(d, action).is_err());
        let mut s = d.owner.store_guard().unwrap();
        let cap = leaving.scope(&d.run);
        let old = s.query_budget_status(&cap).unwrap();
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &cap,
                "former-payer",
                leaving.identity.clone(),
                &"a".repeat(64),
                1
            )
            .is_err()
        );
        let after = s.query_budget_status(&cap).unwrap();
        assert_eq!(old.total_committed_nano, after.total_committed_nano);
        assert_eq!(after.reserved_nano, "0");
        assert_eq!(after.limit_nano, "250");
        reserve(
            &mut s,
            &d.scope,
            &staying.scope(&d.run),
            "retained-payer",
            staying.identity.clone(),
            &"a".repeat(64),
            available,
        )
        .unwrap();
        assert_eq!(
            s.query_budget_status(&d.scope).unwrap().reserved_nano,
            available.to_string()
        );
    }
}

#[test]
fn r851_no_original_account_can_drop_out_of_the_closing_review() {
    let f = joint(true);
    let alias = f.payers[1].alias();
    let before = status(&f.d);
    for selection in [
        json!([]),
        json!(["z".repeat(16)]),
        json!(["a".repeat(16)]),
        json!([alias, alias]),
        json!([alias, f.payers[0].alias()]),
    ] {
        let mut op = proposal(&f, 1, 20);
        op["exitingAccounts"] = selection;
        assert!(inspect(&f.d, op).is_err());
    }
    for n in [1, 3, 8] {
        let mut op = proposal(&f, 1, 10);
        op["previousAccounts"] = json!(n);
        assert!(inspect(&f.d, op).is_err());
    }
    let unpaid = joint(false);
    assert!(inspect(&unpaid.d, proposal(&unpaid, 1, 10)).is_err());
    assert!(inspect(&unpaid.d, proposal(&unpaid, 0, 10)).is_err());
    assert_eq!(before, status(&f.d));
}

#[test]
fn r851_subset_has_a_distinct_strict_wire_contract_and_cannot_transfer_group_consent() {
    let f = joint(true);
    let mut legacy = f.ask(100);
    legacy["exitingAccounts"] = json!([f.payers[0].alias()]);
    assert!(!decodes(legacy));
    let mut omitted = proposal(&f, 1, 120);
    omitted.as_object_mut().unwrap().remove("exitingAccounts");
    assert!(!decodes(omitted));
    let cmd = decision(&f, 1, 100);
    assert!(decodes(cmd.clone()));
    for wrong in [
        Value::Null,
        json!({}),
        json!([7]),
        json!(f.payers[0].alias()),
    ] {
        let mut bad = cmd.clone();
        bad["exitingAccounts"] = wrong;
        assert!(!decodes(bad));
    }
    let before = status(&f.d);
    for i in 0..7 {
        let mut changed = cmd.clone();
        let row = cmd["consents"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["type"] == "leave")
            .unwrap();
        match i {
            0 => {
                changed.as_object_mut().unwrap().remove("exitingAccounts");
            }
            1 => changed["exitingAccounts"] = json!([f.payers[0].alias()]),
            2 => changed["exitingAccounts"] = json!([]),
            3 => changed["consents"][row]["remainingNano"] = json!("240"),
            4 => changed["consents"][row]["earlierNano"] = json!("1"),
            5 => {
                changed["consents"].as_array_mut().unwrap().remove(row);
            }
            _ => changed["consents"].as_array_mut().unwrap().reverse(),
        }
        assert!(renewal(&f.d, changed).is_err(), "{i}");
    }
    let mut full = f.approve(100);
    full["exitingAccounts"] = cmd["exitingAccounts"].clone();
    assert!(renewal(&f.d, full).is_err());
    assert_eq!(before, status(&f.d));
}

#[test]
fn r851_earlier_paired_payments_cannot_be_reissued_or_hidden_by_an_exit() {
    let mut f = joint(true);
    f.advance();
    assert!(inspect(&f.d, proposal(&f, 0, 225)).is_err());
    let action = decision(&f, 0, 224);
    let rows = action["consents"].as_array().unwrap();
    let leaving = rows.iter().find(|c| c["type"] == "leave").unwrap();
    assert_eq!(leaving["earlierNano"], "10");
    assert_eq!(leaving["settledNano"], "10");
    assert_eq!(leaving["remainingNano"], "230");
    assert_eq!(leaving["earlierPeriods"], 1);
    let staying = rows.iter().find(|c| c["type"] == "carry").unwrap();
    assert_eq!(staying["earlierNano"], "13");
    assert_eq!(staying["remainingNano"], "224");
    let result = renewal(&f.d, action).unwrap();
    assert_eq!(result["budget"]["historicalSettledNano"], "46");
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
    let s = f.d.owner.store_guard().unwrap();
    assert_eq!(
        s.query_budget_status(&f.payers[0].scope(&f.d.run))
            .unwrap()
            .settled_nano,
        "20"
    );
    assert_eq!(
        s.query_budget_status(&f.payers[1].scope(&f.d.run))
            .unwrap()
            .settled_nano,
        "26"
    );
}

#[test]
fn r851_cancellation_and_changed_exit_evidence_leave_the_original_authority_intact() {
    let f = joint(true);
    let d = &f.d;
    let page = renewal(d, proposal(&f, 0, 10)).unwrap();
    assert_eq!(page["status"], "scanning");
    assert_eq!(page["exitingAccounts"], json!([f.payers[0].alias()]));
    let cancel = json!({"type":"cancel","ticket":page["ticket"]});
    assert_eq!(renewal(d, cancel).unwrap()["status"], "cancelled");
    assert!(renewal(d, advance_limit(&page)).is_err());
    let confirm = decision(&f, 1, 10);
    d.owner.store_guard().unwrap().conn.execute(
        "UPDATE budget_reservations SET reserved_nano='14' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",[]
    ).unwrap();
    let before = status(d);
    assert!(renewal(d, confirm.clone()).is_err());
    assert!(renewal(d, confirm).is_err());
    assert_eq!(before, status(d));
    assert_eq!(before["restrictedFunding"]["review"], PREVIOUS);
}

#[test]
fn r851_rechecks_the_departing_account_after_audit_or_rolls_back_every_write() {
    let f = joint(true);
    let d = &f.d;
    let before = status(d);
    let action = decision(&f, 1, 40);
    d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER tamper_exit AFTER INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN UPDATE budget_reservations SET reserved_nano='14'
           WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'; END;"
    ).unwrap();
    assert!(renewal(d, action).is_err());
    assert_eq!(before, status(d));
    let s = d.owner.store_guard().unwrap();
    assert_eq!(
        s.query_budget_status(&f.payers[1].scope(&d.run))
            .unwrap()
            .settled_nano,
        "13"
    );
    assert_eq!(
        s.conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE policy=?1",
                [DECISION],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}
