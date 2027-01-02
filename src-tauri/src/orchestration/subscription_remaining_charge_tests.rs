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
        returned.settle_payment_at(&f.d, 15, 5, if paid { 2 } else { 1 }, now_ms() + 1);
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
            "DELETE FROM budget_cycle_rollovers WHERE previous_reset_at_ms=300",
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
    }
}
