//! The group contains an original paid member and one or more unused
//! personal ceilings. All non-paying identities retain independent proofs.
use super::*;

#[path = "subscription_return_choice_tests.rs"]
mod choice;

#[path = "subscription_replacement_tests.rs"]
mod replacement;

fn mixed(count: usize) -> Joint {
    reduced_from(fund_first_pair(count, true))
}

fn fund_first_pair(count: usize, include_unused: bool) -> Joint {
    let f = with_payers(true, count);
    let d = &f.d;
    d.owner.commit(|s| {
        for p in &f.payers[2..] {
            assert_eq!(s.conn.execute(
                "UPDATE dispatches SET submission='prepared' WHERE id=?1 AND state='fenced' AND slot_held=0",
                [&p.dispatch]
            ).unwrap(),1);
        }
        let source=OriginalFunding::load(s,&d.scope,200,PREVIOUS,count,201)?;
        let mut sources=Vec::new();
        let mut scopes=Vec::new();
        for (p,amount) in f.payers.iter().zip([10,13]) {
            let prior=source.payer(&p.identity)?;
            let mut member=prior.0.clone();
            let scope=p.scope(&d.run);
            let turns=[((p.dispatch.clone(),"turn-1".into()),amount)].into_iter().collect();
            member.attach_paid(s,&scope,&d.scope,200,&turns,Some(&prior),101,201)?;
            scopes.push(scope);
            sources.push(member);
        }
        // Supply one audited predecessor with charged and never-used
        // policies. Validate each payment and dormant proof before recording it.
        let idle=source.retiring(s,&scopes,&sources,Retirement::Unused,201,false)?;
        assert_eq!(idle.len(),count-2);
        if include_unused {
            for p in &f.payers[2..] {
                sources.push(source.payer(&p.identity)?.0);
            }
        }
        let grant=Funding::new(s,NEXT.into(),&d.scope,200,300,"200".into(),sources);
        let actor=AuthenticatedPrincipal::desktop_human("main",201);
        s.renew_funded_cycle(&actor,&d.scope,200,300,200,201,None,Some(&grant))?;
        grant.record(s,&d.scope,201)?;
        Ok(())
    }).unwrap();
    f.payers[0].settle(d, 10, true);
    f
}

fn group(f: &Joint, amount: u128) -> Value {
    let mut op = open(f, amount);
    op["type"] = json!("readmitGroup");
    op
}

fn aliases(f: &Joint) -> Vec<String> {
    let mut result = f.payers[1..].iter().map(Payer::alias).collect::<Vec<_>>();
    result.sort();
    result
}

fn approve_group(f: &Joint, amount: u128) -> Value {
    let preview = inspect(&f.d, group(f, amount)).unwrap();
    let mut op = confirm(&preview);
    op["readmittedAccounts"] = json!(aliases(f));
    op
}

#[test]
fn r1256_a_mixed_return_restores_every_individual_only_up_to_the_remaining_balance() {
    let f = mixed(3);
    let before = status(&f.d);
    assert_eq!(before["restrictedFunding"]["accounts"], 1);
    assert!(inspect(&f.d, group(&f, 708)).is_err());
    let op = approve_group(&f, 707);
    assert_eq!(status(&f.d), before);
    let expected = aliases(&f);
    let records = op["consents"].as_array().unwrap();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0]["remainingNano"], "220");
    for (row, alias) in records[1..].iter().zip(&expected) {
        let original = &row["original"];
        assert_eq!(original["accountAlias"], alias.as_str());
        assert_eq!(original["limitNano"], "250");
        if alias == &f.payers[1].alias() {
            assert_eq!(row["type"], "readmitInactive");
            assert_eq!(
                original["earlier"],
                json!({"settledNano":"13","remainingNano":"237","turns":1,"periods":1})
            );
        } else {
            assert_eq!(row["type"], "readmit");
            assert!(original.get("earlier").is_none());
        }
    }
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["consents"], op["consents"]);
    assert_eq!(receipt["readmittedAccounts"], json!(expected));
    assert!(receipt.get("readmittedAccount").is_none());
    assert_eq!(receipt["budget"]["limitNano"], "707");
    assert_eq!(receipt["budget"]["historicalSettledNano"], "43");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 3);
    assert!(renewal(&f.d, op).is_err());
    for raw in [
        "verified-",
        "proof-",
        "dispatch-",
        "session-",
        "instance-",
        "acct:",
        "lastPaidClose",
    ] {
        assert!(!receipt.to_string().contains(raw));
    }
}

#[test]
fn r1256_a_group_receipt_cannot_be_redirected_to_a_single_or_different_set_of_aliases() {
    let f = mixed(3);
    let before = status(&f.d);
    let exact = approve_group(&f, 200);
    let names = aliases(&f);
    for n in 0..10 {
        let mut op = exact.clone();
        match n {
            0 => {
                op.as_object_mut().unwrap().remove("readmittedAccounts");
            }
            1 => op["readmittedAccount"] = json!(names[0]),
            2 => op["readmittedAccounts"] = json!([names[0]]),
            3 => op["readmittedAccounts"] = json!([names[1], names[0]]),
            4 => op["readmittedAccounts"] = json!([names[0], names[0]]),
            5 => op["readmittedAccounts"] = json!([f.payers[0].alias(), names[1]]),
            6 => op["readmittedAccounts"] = json!([]),
            7 => op["consents"].as_array_mut().unwrap().swap(1, 2),
            8 => op["consents"][1]["reference"] = op["consents"][2]["reference"].clone(),
            _ => {
                op["consents"].as_array_mut().unwrap().pop();
            }
        }
        assert!(renewal(&f.d, op).is_err(), "mutation {n}");
        assert_eq!(status(&f.d), before);
    }
    let fresh = approve_group(&f, 200);
    assert!(renewal(&f.d, fresh).is_ok());
}

#[test]
fn r1256_readmission_modes_cannot_guess_the_count_or_pick_one_payer_from_a_group() {
    let one = reduced();
    assert!(inspect(&one.d, group(&one, 200)).is_err());
    let f = mixed(3);
    let before = status(&f.d);
    for mode in ["readmitInactive", "readmitUnused"] {
        let mut op = group(&f, 200);
        op["type"] = json!(mode);
        assert!(inspect(&f.d, op).is_err());
    }
    for count in [0, 2, 5, 6, 7, 8] {
        let mut op = group(&f, 200);
        op["previousAccounts"] = json!(count);
        assert!(renewal(&f.d, op).is_err());
    }
    let mut foreign = group(&f, 200);
    foreign["readmittedAccounts"] = json!(aliases(&f));
    let malformed = serde_json::from_value::<
        crate::orchestration::billing_receipts::entitlement::Request,
    >(
        json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":foreign}}),
    );
    assert!(malformed.is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1256_after_group_approval_a_paid_ceiling_and_unspent_ceiling_still_have_separate_owners() {
    let f = mixed(3);
    renewal(&f.d, approve_group(&f, 707)).unwrap();
    let mut s = f.d.owner.store_guard().unwrap();
    for (index, available) in [(1, 237u128), (2, 250)] {
        let payer = &f.payers[index];
        let cap = payer.scope(&f.d.run);
        let other = &f.payers[3 - index];
        assert!(
            reserve(
                &mut s,
                &f.d.scope,
                &cap,
                &format!("wrong-{index}"),
                other.identity.clone(),
                &"a".repeat(64),
                1
            )
            .is_err()
        );
        assert!(
            reserve(
                &mut s,
                &f.d.scope,
                &cap,
                &format!("too-much-{index}"),
                payer.identity.clone(),
                &"a".repeat(64),
                available + 1
            )
            .is_err()
        );
        assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
        reserve(
            &mut s,
            &f.d.scope,
            &cap,
            &format!("full-{index}"),
            payer.identity.clone(),
            &"a".repeat(64),
            available,
        )
        .unwrap();
        assert_eq!(
            s.query_budget_status(&cap).unwrap().reserved_nano,
            available.to_string()
        );
    }
    assert_eq!(
        s.query_budget_status(&f.d.scope).unwrap().reserved_nano,
        "487"
    );
}

#[test]
fn r1256_failure_on_the_last_member_rolls_back_the_whole_group_and_leaves_the_original_audit() {
    for sql in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
        "UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-c|%' AND state='policy'",
        "UPDATE budget_reservations SET reserved_nano='18' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",
    ] {
        let f = mixed(3);
        let before = status(&f.d);
        let op = approve_group(&f, 707);
        f.d.owner.store_guard().unwrap().conn.execute_batch(&format!(
            "CREATE TRIGGER invalidate_member AFTER INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1'
             BEGIN {sql}; END;"
        )).unwrap();
        assert!(renewal(&f.d, op).is_err(), "{sql}");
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
        assert_eq!(
            store
                .query_budget_status(&f.payers[2].scope(&f.d.run))
                .unwrap()
                .total_committed_nano,
            "0"
        );
    }
}

#[test]
fn r1256_six_returning_members_are_limited_to_seven_total_and_preserve_the_exact_order() {
    let f = mixed(7);
    assert!(inspect(&f.d, group(&f, 1708)).is_err());
    let op = approve_group(&f, 1707);
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["consents"].as_array().unwrap().len(), 7);
    assert_eq!(receipt["readmittedAccounts"], json!(aliases(&f)));
    assert_eq!(receipt["budget"]["limitNano"], "1707");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 7);
}

#[test]
fn r1256_a_later_sibling_payment_requires_a_verified_exit_and_its_own_pair() {
    use crate::orchestration::billing_admission::proof_key;

    for mutation in [
        "UPDATE budget_reservations SET reserved_nano='21' WHERE scope_key LIKE 'acct:verified-a|%' AND turn_id='turn-3'",
        "UPDATE budget_cycle_rollovers SET renewed_by='another' WHERE previous_reset_at_ms=300",
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=201",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-a'",
    ] {
        let f = mixed(3);
        let candidate = &f.payers[2];
        let account = candidate.scope(&f.d.run);
        let key = proof_key(&candidate.identity).unwrap();
        let s = f.d.owner.store_guard().unwrap();
        assert!(s.budget_scope_has_unresolved_actor(&account).unwrap());
        assert!(
            !s.restricted_actor_unresolved(&account, &f.d.scope, &key)
                .unwrap()
        );
        assert!(
            s.restricted_actor_unresolved(&account, &f.d.scope, &"a".repeat(64))
                .unwrap_or(true)
        );
        damage_history(&s.conn, mutation);
        assert!(
            s.restricted_actor_unresolved(&account, &f.d.scope, &key)
                .unwrap_or(true),
            "{mutation}"
        );
    }
}

// Check the live schema first. Only the private test fixture may then
// simulate a broken historical row from before this connection opened.
// Restore and verify the original trigger before exercising the reader.
fn damage_history(conn: &rusqlite::Connection, mutation: &str) {
    if !mutation.starts_with("UPDATE budget_cycle_rollovers SET ") {
        assert_eq!(conn.execute(mutation, []).unwrap(), 1, "{mutation}");
        return;
    }
    let protected = || {
        let failure = conn.execute(mutation, []).unwrap_err();
        assert!(
            matches!(failure,
                rusqlite::Error::SqliteFailure(ref error, Some(ref reason))
                if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER
                    && reason == "immutable budget period"
            ),
            "{failure:?}"
        );
    };
    protected();
    let guard: String = conn
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name='budget_cycle_no_update'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    conn.execute_batch("SAVEPOINT damaged_fixture; DROP TRIGGER budget_cycle_no_update;")
        .unwrap();
    assert_eq!(conn.execute(mutation, []).unwrap(), 1, "{mutation}");
    conn.execute_batch(&guard).unwrap();
    conn.execute_batch("RELEASE damaged_fixture").unwrap();
    protected();
}
