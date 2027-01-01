//! A and B pay the current close. One volunteers to leave. C left at
//! the previous close, with either an untouched limit or a paid history.
use super::*;

fn untouched() -> Joint {
    let mut f = fund_first_pair(3, false);
    f.payers[1].settle(&f.d, 13, true);
    f.review = NEXT;
    f
}

fn previously_paid() -> Joint {
    let mut f = with_payers(true, 3);
    f.payers[2].settle(&f.d, 15, false);
    f.advance_members(true);
    let d = &f.d;
    d.owner
        .commit(|s| {
            let full = OriginalFunding::load(s, &d.scope, 300, NEXT, 3, 301)?;
            let mut scopes = Vec::new();
            let mut members = Vec::new();
            for (payer, amount) in f.payers.iter().zip([10, 13]) {
                let baseline = full.payer(&payer.identity)?;
                let cap = payer.scope(&d.run);
                let id: String = s
                    .conn
                    .query_row(
                        "SELECT json_extract(value_json,'$.operation') FROM settings WHERE key=?1",
                        [budget_scope::personal_limit(&cap)],
                        |row| row.get(0),
                    )
                    .unwrap();
                let mut paid = Member::bind(s, &payer.identity, &d.run, payer.reset(), "250", &id)?;
                let turns = [((payer.dispatch.clone(), "turn-2".into()), amount)]
                    .into_iter()
                    .collect();
                paid.attach_paid(s, &cap, &d.scope, 300, &turns, Some(&baseline), 101, 301)?;
                scopes.push(cap);
                members.push(paid);
            }
            let departed = full.retiring(s, &scopes, &members, Retirement::Inactive, 301, false)?;
            assert_eq!(departed.len(), 1);
            assert_eq!(departed[0].account_alias, f.payers[2].alias());
            let grant = Funding::new(s, REDUCED.into(), &d.scope, 300, 400, "200".into(), members);
            let actor = AuthenticatedPrincipal::desktop_human("main", 301);
            s.renew_funded_cycle(&actor, &d.scope, 300, 400, 200, 301, None, Some(&grant))?;
            grant.record(s, &d.scope, 301)?;
            Ok(())
        })
        .unwrap();
    f.payers[0].settle_period(d, 10, 3);
    f.payers[1].settle_period(d, 13, 3);
    f.review = REDUCED;
    f
}

fn replace(f: &Joint, exit: usize, amount: u128) -> Value {
    let mut request = f.ask(amount);
    request["type"] = json!("replacePayer");
    request["exitingAccounts"] = json!([f.payers[exit].alias()]);
    request["readmit"] = json!(if f.review == NEXT {
        "unused"
    } else {
        "inactive"
    });
    request
}

fn approved(f: &Joint, exit: usize, amount: u128) -> Value {
    let view = inspect(&f.d, replace(f, exit, amount)).unwrap();
    assert_eq!(view["exitingAccounts"], json!([f.payers[exit].alias()]));
    let rows = view["consents"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let leaving = rows.iter().find(|row| row["type"] == "leave").unwrap();
    assert_eq!(leaving["accountAlias"], f.payers[exit].alias());
    assert_eq!(rows[2]["original"]["accountAlias"], f.payers[2].alias());
    let mut cmd = confirm(&view);
    cmd["previousAccounts"] = json!(2);
    cmd["exitingAccounts"] = view["exitingAccounts"].clone();
    cmd["readmittedAccount"] = json!(f.payers[2].alias());
    cmd
}

#[test]
fn r1811_replace_one_current_payer_only_with_the_last_unused_original() {
    let f = untouched();
    let before = status(&f.d);
    // A has 230 left, C has 250. B's 224 cannot follow B out.
    assert!(inspect(&f.d, replace(&f, 1, 481)).is_err());
    let op = approved(&f, 1, 480);
    assert_eq!(op["consents"][2]["type"], "readmit");
    assert_eq!(status(&f.d), before);
    let applied = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(applied["readmittedAccount"], f.payers[2].alias());
    assert_eq!(applied["exitingAccounts"], op["exitingAccounts"]);
    assert_eq!(applied["consents"], op["consents"]);
    assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(applied["budget"]["historicalSettledNano"], "46");
    assert_eq!(applied["budget"]["limitNano"], "480");
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1812_each_replacement_retains_only_its_personal_payment_ancestry_and_reservation() {
    let f = previously_paid();
    // B paid 13 three times. C paid 15 once before leaving.
    assert!(inspect(&f.d, replace(&f, 0, 447)).is_err());
    let op = approved(&f, 0, 446);
    assert_eq!(op["consents"][2]["type"], "readmitInactive");
    assert_eq!(
        op["consents"][2]["original"]["earlier"]["settledNano"],
        "15"
    );
    let applied = renewal(&f.d, op).unwrap();
    assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(applied["budget"]["historicalSettledNano"], "84");
    let mut s = f.d.owner.store_guard().unwrap();
    for (index, available) in [(0, 0u128), (1, 211), (2, 235)] {
        let payer = &f.payers[index];
        let cap = payer.scope(&f.d.run);
        assert!(
            reserve(
                &mut s,
                &f.d.scope,
                &cap,
                &format!("over-{index}"),
                payer.identity.clone(),
                &"a".repeat(64),
                available + 1
            )
            .is_err()
        );
        if available > 0 {
            reserve(
                &mut s,
                &f.d.scope,
                &cap,
                &format!("ok-{index}"),
                payer.identity.clone(),
                &"a".repeat(64),
                available,
            )
            .unwrap();
        }
    }
    assert_eq!(
        s.query_budget_status(&f.d.scope).unwrap().reserved_nano,
        "446"
    );
}

#[test]
fn r1813_both_sides_must_match_the_one_explicit_replacement_decision() {
    let f = untouched();
    let before = status(&f.d);
    for (key, value) in [
        ("readmit", json!("inactive")),
        ("readmit", json!("lapsed")),
        ("previousAccounts", json!(1)),
        ("previousAccounts", json!(7)),
        ("exitingAccounts", json!([f.payers[2].alias()])),
    ] {
        let mut wrong = replace(&f, 1, 200);
        wrong[key] = value;
        assert!(inspect(&f.d, wrong).is_err(), "{key}");
    }
    let full = approved(&f, 1, 200);
    for change in 0..7 {
        let mut wrong = full.clone();
        match change {
            0 => {
                wrong.as_object_mut().unwrap().remove("readmittedAccount");
            }
            1 => {
                wrong.as_object_mut().unwrap().remove("exitingAccounts");
            }
            2 => wrong["exitingAccounts"] = json!([f.payers[0].alias()]),
            3 => wrong["readmittedAccount"] = json!(f.payers[1].alias()),
            4 => wrong["consents"][2]["original"]["limitNano"] = json!("251"),
            5 => wrong["combinedExit"] = json!(true),
            _ => {
                wrong["consents"].as_array_mut().unwrap().pop();
            }
        }
        assert!(renewal(&f.d, wrong).is_err(), "{change}");
        assert_eq!(status(&f.d), before);
    }
    assert!(renewal(&f.d, full).is_ok());
}

#[test]
fn r1813_write_side_changes_to_the_departing_or_returning_proof_cancel_the_entire_exchange() {
    for mutation in [
        "UPDATE budget_reservations SET reserved_nano='18' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
    ] {
        let f = untouched();
        let before = status(&f.d);
        let op = approved(&f, 1, 200);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER withdraw_proof AFTER INSERT ON audit_log
               WHEN NEW.policy='budget.restricted.renewal.v1'
             BEGIN {mutation}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, op).is_err(), "{mutation}");
        assert_eq!(status(&f.d), before);
    }
}
