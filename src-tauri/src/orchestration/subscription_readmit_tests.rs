//! The unspent second policy belongs to the same owner. A second full
//! close is required before the former payer can opt back into funding.
use super::*;

fn reduced() -> Joint {
    let mut f = one_unspent();
    let d = &f.d;
    let payer = &f.payers[0];
    d.owner
        .commit(|s| {
            let full = OriginalFunding::load(s, &d.scope, 200, PREVIOUS, 2, 201)?;
            let baseline = full.payer(&payer.identity)?;
            let mut paid = baseline.0.clone();
            let cap = payer.scope(&d.run);
            let turns = [((payer.dispatch.clone(), "turn-1".into()), 10)]
                .into_iter()
                .collect();
            paid.attach_paid(s, &cap, &d.scope, 200, &turns, Some(&baseline), 101, 201)?;
            let absent = full.retiring(
                s,
                &[cap],
                std::slice::from_ref(&paid),
                crate::orchestration::budget_cycles::restricted::Retirement::Unused,
                201,
                false,
            )?;
            assert_eq!(absent.len(), 1);
            let next = Funding::new(s, NEXT.into(), &d.scope, 200, 300, "200".into(), vec![paid]);
            let actor = AuthenticatedPrincipal::desktop_human("main", 201);
            s.renew_funded_cycle(&actor, &d.scope, 200, 300, 200, 201, None, Some(&next))?;
            next.record(s, &d.scope, 201)?;
            Ok(())
        })
        .unwrap();
    payer.settle(d, 10, true);
    f.review = NEXT;
    f
}

fn open(f: &Joint, amount: u128) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("readmitUnused");
    op["previousAccounts"] = json!(1);
    op
}

fn permit(f: &Joint, amount: u128) -> Value {
    let view = inspect(&f.d, open(f, amount)).unwrap();
    let mut op = confirm(&view);
    op["readmittedAccount"] = json!(f.payers[1].alias());
    op
}

#[test]
fn r1226_returning_unused_limit_joins_only_after_a_second_paid_close_and_a_new_decision() {
    let f = reduced();
    let before = status(&f.d);
    assert_eq!(before["restrictedFunding"]["accounts"], 1);
    let exact = permit(&f, 480);
    assert_eq!(before, status(&f.d));
    assert_eq!(exact["consents"][0]["type"], "carry");
    assert_eq!(exact["consents"][0]["remainingNano"], "230");
    assert_eq!(exact["consents"][1]["type"], "readmit");
    let record = &exact["consents"][1]["original"];
    assert_eq!(record["accountAlias"], f.payers[1].alias());
    assert_eq!(record["limitNano"], "250");
    assert!(record.get("earlier").is_none());
    assert!(record.get("lapsed").is_none());
    let applied = renewal(&f.d, exact.clone()).unwrap();
    assert_eq!(applied["readmittedAccount"], record["accountAlias"]);
    assert_eq!(applied["consents"], exact["consents"]);
    let budget = &applied["budget"];
    assert_eq!(budget["restrictedFunding"]["accounts"], 2);
    assert_eq!(budget["historicalSettledNano"], "20");
    assert_eq!(budget["limitNano"], "480");
    assert!(renewal(&f.d, exact).is_err());
    for private in [
        "verified-b",
        "instance-b",
        "proof-b",
        "session-b",
        "dispatch-b",
        "acct:",
    ] {
        assert!(!applied.to_string().contains(private));
    }
}

#[test]
fn r1226_readmission_honors_both_individual_limits_and_rejects_the_wrong_login() {
    let f = reduced();
    let second = &f.payers[1];
    let scope = second.scope(&f.d.run);
    let action = permit(&f, 480);
    renewal(&f.d, action).unwrap();
    let mut s = f.d.owner.store_guard().unwrap();
    let claim = |s: &mut OrchestrationStore, id: &str, key: &str, amount| {
        reserve(
            s,
            &f.d.scope,
            &scope,
            id,
            second.identity.clone(),
            key,
            amount,
        )
    };
    assert!(claim(&mut s, "switched", &"b".repeat(64), 1).is_err());
    assert!(claim(&mut s, "too-much", &"a".repeat(64), 251).is_err());
    assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "0");
    claim(&mut s, "rejoined", &"a".repeat(64), 250).unwrap();
    assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "250");
    assert_eq!(
        s.query_budget_status(&f.d.scope).unwrap().reserved_nano,
        "250"
    );
}

#[test]
fn r1226_plain_continuation_and_readmission_never_share_consent_or_capacity() {
    let f = reduced();
    assert!(inspect(&f.d, open(&f, 481)).is_err());
    let mut plain = open(&f, 231);
    plain["type"] = json!("recheck");
    plain.as_object_mut().unwrap().remove("previousAccounts");
    assert!(inspect(&f.d, plain.clone()).is_err());
    plain["terms"]["limitNano"] = json!("230");
    let view = inspect(&f.d, plain).unwrap();
    assert_eq!(view["consents"].as_array().unwrap().len(), 1);
    let exact = confirm(&view);
    let mut wrong = exact.clone();
    wrong["readmittedAccount"] = json!(f.payers[1].alias());
    assert!(renewal(&f.d, wrong).is_err());
    let applied = renewal(&f.d, exact).unwrap();
    assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 1);
    assert!(applied.get("readmittedAccount").is_none());
}

#[test]
fn r1226_the_exact_returning_alias_and_supplemental_consent_must_both_be_present() {
    let f = reduced();
    let exact = permit(&f, 200);
    let prior = status(&f.d);
    for i in 0..8 {
        let mut bad = exact.clone();
        match i {
            0 => {
                bad.as_object_mut().unwrap().remove("readmittedAccount");
            }
            1 => bad["readmittedAccount"] = json!(f.payers[0].alias()),
            2 => bad["consents"][1]["original"]["sourceReview"] = json!(PREVIOUS),
            3 => bad["consents"][1]["type"] = json!("unused"),
            4 => bad["retireUnused"] = json!(true),
            5 => bad["consents"][1]["original"]["limitNano"] = json!("249"),
            6 => {
                bad["consents"].as_array_mut().unwrap().pop();
            }
            _ => bad["previousFunding"] = json!(PREVIOUS),
        }
        assert!(renewal(&f.d, bad).is_err(), "{i}");
    }
    assert_eq!(status(&f.d), prior);
    assert!(renewal(&f.d, exact).is_ok());
}

#[test]
fn r1226_a_prior_approval_does_not_authorize_an_extra_payer_or_an_invented_count() {
    let f = one_unspent();
    let mut nonexistent = open(&f, 20);
    nonexistent["previousAccounts"] = json!(2);
    assert!(inspect(&f.d, nonexistent).is_err());
    let f = reduced();
    for n in [0, 2, 6, 7, 8] {
        let mut wrong = open(&f, 20);
        wrong["previousAccounts"] = json!(n);
        assert!(renewal(&f.d, wrong).is_err());
    }
    let mut stale = open(&f, 20);
    stale["previousFunding"] = json!(PREVIOUS);
    assert!(inspect(&f.d, stale).is_err());
}

#[test]
fn r1226_readmission_rechecks_audit_and_login_witnesses_before_changing_the_run_cap() {
    for sql in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "DELETE FROM sessions WHERE dispatch_id='dispatch-b'",
        "UPDATE dispatches SET submission='accepted' WHERE id='dispatch-b'",
        "UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-b|%' AND state='policy'",
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=103",
    ] {
        let f = reduced();
        let action = permit(&f, 200);
        let before = status(&f.d);
        assert_eq!(
            f.d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [])
                .unwrap(),
            1
        );
        assert!(renewal(&f.d, action.clone()).is_err());
        assert!(renewal(&f.d, action).is_err());
        assert_eq!(
            status(&f.d)["restrictedFunding"],
            before["restrictedFunding"]
        );
    }
}

#[test]
fn r1226_a_write_side_change_to_the_dormant_limit_rolls_back_both_grant_and_audit() {
    let f = reduced();
    let before = status(&f.d);
    let action = permit(&f, 200);
    f.d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER alter_returning AFTER INSERT ON audit_log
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
                "SELECT COUNT(*) FROM audit_log WHERE policy=?1",
                [DECISION],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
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
