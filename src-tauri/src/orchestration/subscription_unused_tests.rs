//! A proposed-but-never-submitted dispatch has a fixed login, an exit
//! witness and no observed usage. Missing payment alone is not evidence.
use super::*;

#[path = "subscription_readmit_tests.rs"]
mod readmit;

fn one_unspent() -> Joint {
    let f = joint(false);
    let n=f.d.owner.store_guard().unwrap().conn.execute(
        "UPDATE dispatches SET submission='prepared' WHERE id='dispatch-b' AND state='fenced' AND slot_held=0",[]
    ).unwrap();
    assert_eq!(n, 1);
    f
}

fn check(f: &Joint) -> Value {
    let mut op = f.open();
    op["type"] = json!("recheckUnused");
    op
}

fn ask(f: &Joint, amount: u128) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("recheckUnused");
    op
}

fn approve(f: &Joint, amount: u128) -> Value {
    let preview = inspect(&f.d, ask(f, amount)).unwrap();
    let mut op = confirm(&preview);
    op["previousAccounts"] = json!(2);
    op["retireUnused"] = json!(true);
    op
}

#[test]
fn r871_zero_use_requires_the_exact_old_identity_witness_and_no_payment_or_outstanding_actor() {
    let f = one_unspent();
    let view = done(&f.d, read(&f.d, check(&f)).unwrap()).unwrap();
    let items = view["unusedAccounts"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let unused = &items[0];
    assert_eq!(unused["provider"], "codex");
    assert_eq!(unused["accountAlias"], f.payers[1].alias());
    assert_eq!(unused["limitNano"], "250");
    assert_eq!(unused["resetAtMs"], f.payers[1].reset());
    assert_eq!(unused["issuerAlias"].as_str().unwrap().len(), 16);
    assert_eq!(unused["sourceReview"].as_str().unwrap().len(), 64);
    assert_eq!(view["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(view["payerHistory"][0]["accountAlias"], f.payers[0].alias());
    assert_eq!(view["payerHistory"].as_array().unwrap().len(), 1);
    for private in [
        "verified-b",
        "instance-b",
        "proof-b",
        "session-b",
        "dispatch-b",
        "acct:",
    ] {
        assert!(!view.to_string().contains(private));
    }
    let paid = joint(true);
    assert!(inspect(&paid.d, ask(&paid, 10)).is_err());
    let unresolved = joint(false);
    assert!(inspect(&unresolved.d, ask(&unresolved, 10)).is_err());
}

#[test]
fn r871_excludes_the_entire_unused_ceiling_even_when_it_would_cover_one_extra_nanodollar() {
    let f = one_unspent();
    let before = status(&f.d);
    assert!(inspect(&f.d, ask(&f, 241)).is_err());
    assert!(inspect(&f.d, f.ask(240)).is_err());
    assert_eq!(before, status(&f.d));
    let request = approve(&f, 240);
    let rows = request["consents"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["type"], "continue");
    assert_eq!(rows[0]["remainingNano"], "240");
    assert_eq!(rows[1]["type"], "unused");
    assert_eq!(rows[1]["original"]["accountAlias"], f.payers[1].alias());
    let reply = renewal(&f.d, request.clone()).unwrap();
    assert_eq!(reply["previousAccounts"], 2);
    assert_eq!(reply["retireUnused"], true);
    assert_eq!(reply["budget"]["restrictedFunding"]["accounts"], 1);
    assert_eq!(reply["budget"]["historicalSettledNano"], "10");
    assert_eq!(reply["budget"]["limitNano"], "240");
    assert_eq!(reply["consents"], request["consents"]);
    assert!(renewal(&f.d, request).is_err());
    let mut s = f.d.owner.store_guard().unwrap();
    let inactive = &f.payers[1];
    let cap = inactive.scope(&f.d.run);
    assert!(
        reserve(
            &mut s,
            &f.d.scope,
            &cap,
            "idle-next",
            inactive.identity.clone(),
            &"a".repeat(64),
            1
        )
        .is_err()
    );
    let status = s.query_budget_status(&cap).unwrap();
    assert_eq!(status.limit_nano, "250");
    assert_eq!(status.total_committed_nano, "0");
    let active = &f.payers[0];
    reserve(
        &mut s,
        &f.d.scope,
        &active.scope(&f.d.run),
        "approved",
        active.identity.clone(),
        &"a".repeat(64),
        240,
    )
    .unwrap();
}

#[test]
fn r871_disallows_implicit_retirement_and_changes_to_the_unused_receipt_or_personal_limit() {
    let f = one_unspent();
    let before = status(&f.d);
    let exact = approve(&f, 70);
    for i in 0..9 {
        let mut op = exact.clone();
        match i {
            0 => {
                op.as_object_mut().unwrap().remove("retireUnused");
            }
            1 => op["consents"][1]["original"]["accountAlias"] = json!(f.payers[0].alias()),
            2 => op["consents"][1]["original"]["limitNano"] = json!("1"),
            3 => op["consents"][1]["original"]["resetAtMs"] = json!(f.payers[0].reset()),
            4 => op["consents"][1]["original"]["sourceReview"] = json!(NEXT),
            5 => {
                op["consents"].as_array_mut().unwrap().pop();
            }
            6 => op["exitingAccounts"] = json!([f.payers[1].alias()]),
            7 => op["previousAccounts"] = json!(3),
            _ => op["consents"].as_array_mut().unwrap().reverse(),
        }
        assert!(renewal(&f.d, op).is_err(), "{i}");
    }
    for bad in [Value::Null, json!(false), json!([]), json!("true")] {
        let mut op = exact.clone();
        op["retireUnused"] = bad;
        let decoded = serde_json::from_value::<
            crate::orchestration::billing_receipts::entitlement::Request,
        >(
            json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":op}}),
        );
        assert!(decoded.is_err());
    }
    assert_eq!(before, status(&f.d));
}

#[test]
fn r871_a_missing_pin_revoked_login_new_hold_or_removed_exit_blocks_the_unused_decision() {
    for sql in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "DELETE FROM settings WHERE key LIKE 'provider.witness.v1.%'",
        "DELETE FROM sessions WHERE dispatch_id='dispatch-b'",
        "UPDATE dispatches SET submission='accepted' WHERE id='dispatch-b'",
        "UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-b|%' AND state='policy'",
    ] {
        let f = one_unspent();
        let op = approve(&f, 12);
        let before = status(&f.d);
        assert!(
            f.d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [])
                .unwrap()
                > 0
        );
        assert!(renewal(&f.d, op.clone()).is_err());
        assert!(renewal(&f.d, op).is_err());
        assert_eq!(
            status(&f.d)["restrictedFunding"],
            before["restrictedFunding"]
        );
    }
}

#[test]
fn r871_post_approval_mutations_of_an_unused_ceiling_rollback_the_close_and_audit_pair() {
    let f = one_unspent();
    let before = status(&f.d);
    let action = approve(&f, 90);
    f.d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER alter_idle AFTER INSERT ON audit_log
         WHEN NEW.policy='budget.restricted.renewal.v1' BEGIN
           UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-b|%' AND state='policy';
         END;"
    ).unwrap();
    assert!(renewal(&f.d, action).is_err());
    assert_eq!(status(&f.d), before);
    let s = f.d.owner.store_guard().unwrap();
    assert_eq!(
        s.conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE policy=?1",
                [DECISION],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    assert_eq!(
        s.conn
            .query_row(
                "SELECT warned_80 FROM budget_reservations WHERE scope_key=?1 AND state='policy'",
                [f.payers[1].scope(&f.d.run)],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}
