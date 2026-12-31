//! A paid contributor was removed from the second close. Only the same
//! identity may request its remaining personal balance after the third.
use super::*;
#[path = "subscription_return_group_tests.rs"]
mod group;
use crate::orchestration::{budget_cycles::restricted::Retirement, budget_scope};

const REDUCED: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

fn reduced() -> Joint {
    reduced_from(inactive())
}

fn reduced_from(mut f: Joint) -> Joint {
    let d = &f.d;
    let payer = &f.payers[0];
    d.owner
        .commit(|s| {
            let full = OriginalFunding::load(s, &d.scope, 300, NEXT, f.payers.len(), 301)?;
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
            let turns = [((payer.dispatch.clone(), "turn-2".into()), 10)]
                .into_iter()
                .collect();
            paid.attach_paid(s, &cap, &d.scope, 300, &turns, Some(&baseline), 101, 301)?;
            let departed = full.retiring(
                s,
                &[cap],
                std::slice::from_ref(&paid),
                Retirement::Inactive,
                301,
                false,
            )?;
            assert_eq!(departed.len(), f.payers.len() - 1);
            for payer in f.payers.iter().skip(1) {
                assert!(
                    departed
                        .iter()
                        .any(|row| row.account_alias == payer.alias())
                );
            }
            let next = Funding::new(
                s,
                REDUCED.into(),
                &d.scope,
                300,
                400,
                "200".into(),
                vec![paid],
            );
            let actor = AuthenticatedPrincipal::desktop_human("main", 301);
            s.renew_funded_cycle(&actor, &d.scope, 300, 400, 200, 301, None, Some(&next))?;
            next.record(s, &d.scope, 301)?;
            Ok(())
        })
        .unwrap();
    payer.settle_period(d, 10, 3);
    f.review = REDUCED;
    f
}

fn open(f: &Joint, amount: u128) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("readmitInactive");
    op["previousAccounts"] = json!(1);
    op
}

fn permit(f: &Joint, amount: u128) -> Value {
    let preview = inspect(&f.d, open(f, amount)).unwrap();
    let mut op = confirm(&preview);
    op["readmittedAccount"] = json!(f.payers[1].alias());
    op
}

#[test]
fn r1246_an_older_paid_close_is_disclosed_and_only_its_remaining_limit_can_be_restored() {
    let f = reduced();
    let before = status(&f.d);
    assert_eq!(before["restrictedFunding"]["accounts"], 1);
    assert!(inspect(&f.d, open(&f, 458)).is_err());
    let exact = permit(&f, 457);
    assert_eq!(status(&f.d), before);
    let current = &exact["consents"][0];
    assert_eq!(current["type"], "carry");
    assert_eq!(current["earlierNano"], "20");
    assert_eq!(current["settledNano"], "10");
    assert_eq!(current["remainingNano"], "220");
    let returning = &exact["consents"][1];
    assert_eq!(returning["type"], "readmitInactive");
    let record = &returning["original"];
    assert_eq!(record["accountAlias"], f.payers[1].alias());
    assert_eq!(record["limitNano"], "250");
    assert_eq!(
        record["earlier"],
        json!({"settledNano":"13","remainingNano":"237","turns":1,"periods":1})
    );
    assert!(record.get("lapsed").is_none());
    let receipt = renewal(&f.d, exact.clone()).unwrap();
    assert_eq!(receipt["readmittedAccount"], record["accountAlias"]);
    assert_eq!(receipt["consents"], exact["consents"]);
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "43");
    assert_eq!(receipt["budget"]["limitNano"], "457");
    assert!(renewal(&f.d, exact).is_err());
    for secret in [
        "verified-b",
        "instance-b",
        "dispatch-b",
        "proof-b",
        "session-b",
        "acct:",
        "lastPaidClose",
    ] {
        assert!(!receipt.to_string().contains(secret));
    }
    let s = f.d.owner.store_guard().unwrap();
    let record: String = s.conn.query_row(
        "SELECT restricted_funding_json FROM budget_cycle_rollovers WHERE scope_key=?1 AND previous_reset_at_ms=400",
        [&f.d.scope], |row|row.get(0)
    ).unwrap();
    let grant: Value = serde_json::from_str(&record).unwrap();
    assert_eq!(grant["members"][1]["opening"]["lastPaidClose"], 200);
    assert!(
        grant["members"][0]["opening"]
            .get("lastPaidClose")
            .is_none()
    );
}

#[test]
fn r1246_unspent_and_previously_paid_members_cannot_share_a_ticket_or_confirmation() {
    let f = reduced();
    let mut unspent = open(&f, 200);
    unspent["type"] = json!("readmitUnused");
    assert!(inspect(&f.d, unspent).is_err());
    let mut plain = open(&f, 221);
    plain["type"] = json!("recheck");
    plain.as_object_mut().unwrap().remove("previousAccounts");
    assert!(inspect(&f.d, plain.clone()).is_err());
    plain["terms"]["limitNano"] = json!("220");
    let preview = inspect(&f.d, plain).unwrap();
    assert_eq!(preview["consents"].as_array().unwrap().len(), 1);
    let exact = permit(&f, 200);
    let before = status(&f.d);
    for index in 0..8 {
        let mut bad = exact.clone();
        match index {
            0 => {
                bad.as_object_mut().unwrap().remove("readmittedAccount");
            }
            1 => bad["readmittedAccount"] = json!(f.payers[0].alias()),
            2 => bad["consents"][1]["type"] = json!("readmit"),
            3 => bad["consents"][1]["original"]["earlier"]["remainingNano"] = json!("250"),
            4 => bad["consents"][1]["original"]["earlier"]["settledNano"] = json!("0"),
            5 => bad["consents"][1]["original"]["earlier"]["periods"] = json!(2),
            6 => bad["consents"][1]["reference"] = json!("b".repeat(64)),
            _ => {
                bad["consents"][1]["original"]
                    .as_object_mut()
                    .unwrap()
                    .remove("earlier");
            }
        }
        assert!(renewal(&f.d, bad).is_err(), "mutation {index}");
        assert_eq!(status(&f.d), before);
    }
    let fresh = permit(&f, 200);
    assert_eq!(renewal(&f.d, fresh).unwrap()["budget"]["limitNano"], "200");
}

#[test]
fn r1246_a_returning_payer_stays_capped_after_readmission_and_login_switches_cannot_spend() {
    let f = reduced();
    renewal(&f.d, permit(&f, 457)).unwrap();
    let p = &f.payers[1];
    let scope = p.scope(&f.d.run);
    let mut s = f.d.owner.store_guard().unwrap();
    for (id, login, amount) in [("switch", "b", 1), ("over", "a", 238)] {
        assert!(
            reserve(
                &mut s,
                &f.d.scope,
                &scope,
                id,
                p.identity.clone(),
                &login.repeat(64),
                amount
            )
            .is_err()
        );
    }
    assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "0");
    reserve(
        &mut s,
        &f.d.scope,
        &scope,
        "again",
        p.identity.clone(),
        &"a".repeat(64),
        237,
    )
    .unwrap();
    let personal = s.query_budget_status(&scope).unwrap();
    assert_eq!(personal.reserved_nano, "237");
    assert_eq!(personal.settled_nano, "13");
    assert_eq!(personal.total_committed_nano, "250");
    assert_eq!(
        s.query_budget_status(&f.d.scope).unwrap().reserved_nano,
        "237"
    );
}

#[test]
fn r1246_both_sides_of_the_original_pair_and_the_exact_old_proof_are_checked_inside_the_write() {
    for change in [
        "UPDATE budget_reservations SET reserved_nano='19' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",
        "UPDATE budget_reservations SET updated_at_ms=updated_at_ms+1 WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'run:%'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "DELETE FROM sessions WHERE dispatch_id='dispatch-b'",
    ] {
        let f = reduced();
        let before = status(&f.d);
        let op = permit(&f, 457);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER changed_pair AFTER INSERT ON audit_log
             WHEN NEW.policy='budget.restricted.renewal.v1' BEGIN {change}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, op).is_err(), "{change}");
        assert_eq!(status(&f.d), before);
        let store = f.d.owner.store_guard().unwrap();
        assert_eq!(
            store
                .conn
                .query_row(
                    "SELECT count(*) FROM audit_log WHERE policy=?1",
                    [DECISION],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            3
        );
        assert_eq!(
            store
                .query_budget_status(&f.payers[1].scope(&f.d.run))
                .unwrap()
                .settled_nano,
            "13"
        );
    }
}

#[test]
fn r1246_a_dispatch_cannot_use_a_prior_payment_if_its_run_side_has_changed_since_consent() {
    let f = reduced();
    renewal(&f.d, permit(&f, 230)).unwrap();
    let p = &f.payers[1];
    let scope = p.scope(&f.d.run);
    let mut s = f.d.owner.store_guard().unwrap();
    assert_eq!(s.conn.execute(
        "UPDATE budget_reservations SET updated_at_ms=updated_at_ms+1 WHERE dispatch_id=?1 AND scope_key=?2",
        params![p.dispatch, f.d.scope]
    ).unwrap(),1);
    assert!(
        reserve(
            &mut s,
            &f.d.scope,
            &scope,
            "changed",
            p.identity.clone(),
            &"a".repeat(64),
            1
        )
        .is_err()
    );
    assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "0");
}
