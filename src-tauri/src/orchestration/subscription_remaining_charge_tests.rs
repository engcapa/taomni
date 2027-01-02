//! Only the exact prior approval for the exiting original member can
//! explain charges in the replacement period; never authorize a new payer.
use super::*;
use crate::orchestration::{billing_admission, budget_cycles::restricted::other_payer};

#[test]
fn r2871_a_later_signed_charge_keeps_the_exact_joint_replacement_departure() {
    for paid in [false, true] {
        let f = partial(paid, 2);
        let op = approve_replacement(&f, 100, paid, 2);
        let receipt = renewal(&f.d, op).unwrap();
        let historical = if paid { "81" } else { "66" };
        let left = &f.payers[1];
        let returned = &f.payers[2];
        let key = billing_admission::proof_key(&left.identity).unwrap();
        let reviewed = left.scope(&f.d.run);
        // No artificial claims against the original full-cap tests. These
        // are the actual account/run pair, statement and reconciliation on
        // the returned dispatch in a new period after the approval.
        let _report = returned.settle_rows_at(&f.d, 15, 5, if paid { 2 } else { 1 }, now_ms() + 1);
        let after = status(&f.d);
        assert_eq!(after["historicalSettledNano"], historical);
        assert_eq!(after["settledNano"], "15");
        assert_eq!(after["limitNano"], "100");
        let s = f.d.owner.store_guard().unwrap();
        let other = || other_payer(&s, &reviewed, &key, &f.d.run, &returned.dispatch);
        assert!(other().unwrap());
        s.conn.execute_batch("SAVEPOINT orphan_charge").unwrap();
        s.conn.execute("INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,settled_nano,state,updated_at_ms,reset_at_ms)
            VALUES(?1,'missing-pair','old','250','1','1','settled',125,?2)",params![&reviewed,left.reset()]).unwrap();
        assert!(!other().unwrap_or(false));
        s.conn
            .execute_batch("ROLLBACK TO orphan_charge; RELEASE orphan_charge")
            .unwrap();
        assert!(other().unwrap());
        // A read-only attribution is not an authority to re-admit a
        // departed payer by reusing the otherwise valid replacement.
        let end = after["resetAtMs"].as_i64().unwrap();
        let next_group = OriginalFunding::load(
            &s,
            &f.d.scope,
            end,
            receipt["review"].as_str().unwrap(),
            2,
            end + 1,
        )
        .unwrap();
        assert!(
            next_group
                .readmit(&s, end + 1, Readmission::Remaining(2))
                .is_err()
        );
        assert_eq!(s.query_budget_status(&reviewed).unwrap().settled_nano, "26");
        assert_eq!(
            s.query_budget_status(&returned.scope(&f.d.run))
                .unwrap()
                .settled_nano,
            if paid { "30" } else { "15" }
        );
        let operation = format!(
            "joint-replacement:{}",
            receipt["operationId"].as_str().unwrap()
        );
        let digests: i64 = s
            .conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE operation_id=?1
             AND length(result)=64 AND result NOT GLOB '*[^0-9a-f]*'",
                [&operation],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(digests, 3);
        for mutation in [
            "DELETE FROM audit_log WHERE id=(SELECT min(id) FROM audit_log WHERE policy='budget.restricted.joint-replacement-consent.v1')",
            "DELETE FROM audit_log WHERE id=(SELECT id FROM audit_log WHERE policy='budget.restricted.joint-replacement-consent.v1' ORDER BY id LIMIT 1 OFFSET 1)",
            "DELETE FROM audit_log WHERE id=(SELECT max(id) FROM audit_log WHERE policy='budget.restricted.joint-replacement-consent.v1')",
            "UPDATE audit_log SET result=(SELECT result FROM audit_log WHERE policy='budget.restricted.joint-replacement-consent.v1' ORDER BY id DESC LIMIT 1) WHERE id=(SELECT min(id) FROM audit_log WHERE policy='budget.restricted.joint-replacement-consent.v1')",
            "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=301",
            "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        ] {
            s.conn
                .execute_batch("SAVEPOINT broken_replacement")
                .unwrap();
            s.conn.execute_batch(mutation).unwrap();
            assert!(!other().unwrap_or(false), "{mutation}");
            s.conn
                .execute_batch("ROLLBACK TO broken_replacement; RELEASE broken_replacement")
                .unwrap();
            assert!(other().unwrap());
        }
        // Persisted periods are immutable. Prove the trigger still rejects
        // the write; exercise a damaged projection on a temporary copy used
        // only by the read path, without changing the production trigger.
        let error=s.conn.execute(
            "DELETE FROM main.budget_cycle_rollovers WHERE scope_key=?1 AND previous_reset_at_ms=300",
            [&f.d.scope]).unwrap_err();
        assert_eq!(error.to_string(), "immutable budget period");
        assert!(other().unwrap());
        s.conn
            .execute_batch(
                "SAVEPOINT missing_period;
            CREATE TEMP TABLE budget_cycle_rollovers AS SELECT * FROM main.budget_cycle_rollovers;",
            )
            .unwrap();
        assert!(
            other().unwrap(),
            "intact projected history must remain valid"
        );
        assert_eq!(s.conn.execute("DELETE FROM temp.budget_cycle_rollovers WHERE scope_key=?1 AND previous_reset_at_ms=300",[&f.d.scope]).unwrap(),1);
        assert!(!other().unwrap_or(false));
        s.conn
            .execute_batch("ROLLBACK TO missing_period; RELEASE missing_period")
            .unwrap();
        assert!(other().unwrap());
        assert!(
            !other_payer(
                &s,
                &reviewed,
                &billing_admission::proof_key(&f.payers[0].identity).unwrap(),
                &f.d.run,
                &returned.dispatch
            )
            .unwrap_or(false)
        );
        // Strip the newer receipt and restore a *valid* pre-receipt master
        // audit, not merely a corrupt hash. It still describes an existing
        // allocation, but cannot prove which payer supplied the later turn.
        let (raw, master): (String, String) = s
            .conn
            .query_row(
                "SELECT restricted_funding_json,json_extract(restricted_funding_json,'$.operation')
            FROM budget_cycle_rollovers WHERE scope_key=?1 AND next_reset_at_ms=?2",
                params![f.d.scope, end],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let private = format!("budget.restricted.joint.v1.{master}");
        assert!(raw.len() <= 8192);
        assert!(
            serde_json::from_str::<Value>(&raw)
                .unwrap()
                .get("jointReplacement")
                .is_none()
        );
        let evidence: String = s
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1",
                [&private],
                |r| r.get(0),
            )
            .unwrap();
        let proof: Value = serde_json::from_str(&evidence).unwrap();
        for malformed in [
            Value::Null,
            {
                let mut x = proof.clone();
                x["seats"] = json!(vec![x["seats"][0].clone(); 8]);
                x
            },
            {
                let mut x = proof.clone();
                x["seats"] = json!([]);
                x
            },
            {
                let mut x = proof.clone();
                x["seats"][0]["consent"]["reference"] = json!("0".repeat(40_000));
                x
            },
        ] {
            s.conn.execute_batch("SAVEPOINT malformed").unwrap();
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE settings SET value_json=?1 WHERE key=?2",
                        params![malformed.to_string(), private]
                    )
                    .unwrap(),
                1
            );
            assert!(!other().unwrap_or(false));
            s.conn
                .execute_batch("ROLLBACK TO malformed; RELEASE malformed")
                .unwrap();
        }
        let reviewed_grant = after["restrictedFunding"]["review"].as_str().unwrap();
        let loads =
            || OriginalFunding::load(&s, &f.d.scope, end, reviewed_grant, 2, end + 1).is_ok();
        let legacy_audit =
            json!({"operation":master,"funding":hex::encode(Sha256::digest(raw.as_bytes()))})
                .to_string();
        s.conn.execute_batch("SAVEPOINT stripped_anchor").unwrap();
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE audit_log SET result=?1 WHERE operation_id=?2",
                    params![legacy_audit, master]
                )
                .unwrap(),
            1
        );
        assert!(!loads() && !other().unwrap_or(false));
        // Leaving just the private body or just the independent consent
        // receipts is never the same as an actual older grant.
        s.conn.execute_batch("SAVEPOINT only_audit").unwrap();
        assert_eq!(
            s.conn
                .execute("DELETE FROM settings WHERE key=?1", [&private])
                .unwrap(),
            1
        );
        assert!(!loads() && !other().unwrap_or(false));
        s.conn
            .execute_batch("ROLLBACK TO only_audit; RELEASE only_audit")
            .unwrap();
        assert_eq!(
            s.conn
                .execute("DELETE FROM audit_log WHERE operation_id=?1", [&operation])
                .unwrap(),
            3
        );
        assert!(!loads() && !other().unwrap_or(false));
        assert_eq!(
            s.conn
                .execute("DELETE FROM settings WHERE key=?1", [&private])
                .unwrap(),
            1
        );
        assert!(loads(), "valid legacy aggregate remains readable");
        assert!(!other().unwrap_or(false));
        s.conn
            .execute_batch("ROLLBACK TO stripped_anchor; RELEASE stripped_anchor")
            .unwrap();
        assert!(loads() && other().unwrap());
        s.conn.execute_batch("SAVEPOINT private_missing").unwrap();
        assert_eq!(
            s.conn
                .execute("DELETE FROM settings WHERE key=?1", [&private])
                .unwrap(),
            1
        );
        assert!(!loads() && !other().unwrap_or(false));
        s.conn
            .execute_batch("ROLLBACK TO private_missing; RELEASE private_missing")
            .unwrap();
        assert!(other().unwrap());
        drop(s);
        deny_mixed_later_roster(&f, paid, end, reviewed_grant);
    }
}

// A genuinely funded subsequent period changes A+C to C alone. Even with
// both the old replacement and the new C charge valid, that mixed path is
// not the narrow B departure proof that was actually reviewed.
fn deny_mixed_later_roster(f: &Joint, paid: bool, end: i64, review: &str) {
    let d = &f.d;
    let payer = &f.payers[2];
    let personal = payer.scope(&d.run);
    let next = end + 5_000;
    d.owner
        .commit(|s| {
            let original = OriginalFunding::load(s, &d.scope, end, review, 2, end + 1)?;
            let baseline = original.payer(&payer.identity)?;
            let id: String = s
                .conn
                .query_row(
                    "SELECT json_extract(value_json,'$.operation') FROM settings WHERE key=?1",
                    [budget_scope::personal_limit(&personal)],
                    |r| r.get(0),
                )
                .unwrap();
            let mut after = Member::bind(s, &payer.identity, &d.run, payer.reset(), "250", &id)?;
            let turns = [((payer.dispatch.clone(), "turn-5".into()), 15)]
                .into_iter()
                .collect();
            after.attach_paid(
                s,
                &personal,
                &d.scope,
                end,
                &turns,
                Some(&baseline),
                101,
                end + 1,
            )?;
            let exits = original.retiring(
                s,
                std::slice::from_ref(&personal),
                std::slice::from_ref(&after),
                Retirement::Inactive,
                end + 1,
                false,
            )?;
            assert_eq!(exits.len(), 1);
            assert_eq!(exits[0].account_alias, f.payers[0].alias());
            let grant = Funding::new(
                s,
                "0e".repeat(32),
                &d.scope,
                end,
                next,
                "100".into(),
                vec![after],
            );
            let owner = AuthenticatedPrincipal::desktop_human("main", end + 1);
            s.renew_funded_cycle(
                &owner,
                &d.scope,
                end,
                next,
                100,
                end + 1,
                None,
                Some(&grant),
            )?;
            grant.record(s, &d.scope, end + 1)?;
            Ok(())
        })
        .unwrap();
    let _report = payer.settle_rows_at(d, 15, 6, if paid { 3 } else { 2 }, end + 11);
    let s = d.owner.store_guard().unwrap();
    let after = s.query_budget_status(&d.scope).unwrap();
    assert_eq!(
        after.historical_settled_nano,
        if paid { "96" } else { "81" }
    );
    assert_eq!(after.settled_nano, "15");
    assert_eq!(after.limit_nano, "100");
    assert_eq!(
        s.query_budget_status(&personal).unwrap().settled_nano,
        if paid { "45" } else { "30" }
    );
    assert_eq!(
        s.query_budget_status(&f.payers[0].scope(&d.run))
            .unwrap()
            .settled_nano,
        "40"
    );
    let reviewed = f.payers[1].scope(&d.run);
    let key = billing_admission::proof_key(&f.payers[1].identity).unwrap();
    assert!(!other_payer(&s, &reviewed, &key, &d.run, &payer.dispatch).unwrap_or(false));
    assert_eq!(s.query_budget_status(&reviewed).unwrap().settled_nano, "26");
}

#[path = "subscription_departure_chronology_tests.rs"]
mod chronology;
