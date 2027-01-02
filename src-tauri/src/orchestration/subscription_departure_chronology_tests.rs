//! Exact original-role chronology with disposable signed-service fixtures.
use super::*;

#[test]
fn r3061_original_joint_replacement_cannot_use_an_exit_observed_after_approval() {
    for paid in [false, true] {
        let f = partial(paid, 2);
        let receipt = renewal(&f.d, approve_replacement(&f, 100, paid, 2)).unwrap();
        let left = &f.payers[1];
        let returned = &f.payers[2];
        let key = billing_admission::proof_key(&left.identity).unwrap();
        let account = left.scope(&f.d.run);
        let _report = returned.settle_rows_at(&f.d, 15, 5, if paid { 2 } else { 1 }, now_ms() + 1);
        let before = status(&f.d);
        let s = f.d.owner.store_guard().unwrap();
        let approved: i64 = s
            .conn
            .query_row(
                "SELECT renewed_at_ms FROM budget_cycle_rollovers
             WHERE scope_key=?1 AND next_reset_at_ms=?2",
                params![f.d.scope, before["resetAtMs"].as_i64().unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        let other = || other_payer(&s, &account, &key, &f.d.run, &returned.dispatch);
        assert!(other().unwrap());
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            if paid { "81" } else { "66" }
        );
        // Each original role has its own exact evidence. A subsequent valid
        // observation of any of them is too late to justify this older approval.
        for payer in &f.payers {
            s.conn.execute_batch("SAVEPOINT future_exit").unwrap();
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE fenced_dispatch_exits SET confirmed_at_ms=?1 WHERE dispatch_id=?2",
                        params![approved + 1, payer.dispatch],
                    )
                    .unwrap(),
                1
            );
            assert!(s.has_fenced_exit_proof(&payer.dispatch).unwrap());
            assert!(
                !other().unwrap_or(false),
                "a later exit cannot prove the original approval"
            );
            // Equal milliseconds preserve legitimate historical approvals.
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE fenced_dispatch_exits SET confirmed_at_ms=?1 WHERE dispatch_id=?2",
                        params![approved, payer.dispatch],
                    )
                    .unwrap(),
                1
            );
            assert!(other().unwrap());
            s.conn
                .execute_batch("ROLLBACK TO future_exit; RELEASE future_exit")
                .unwrap();
            assert!(other().unwrap());
        }
        assert_eq!(s.query_budget_status(&account).unwrap().settled_nano, "26");
        assert_eq!(
            s.query_budget_status(&returned.scope(&f.d.run))
                .unwrap()
                .settled_nano,
            if paid { "30" } else { "15" }
        );
        drop(s);
        assert_eq!(status(&f.d), before);
    }
}

fn review_original(f: &Joint, now: i64) -> Result<OriginalFunding, OrchestrationError> {
    let closing = status(&f.d)["resetAtMs"].as_i64().unwrap();
    let store = f.d.owner.store_guard()?;
    OriginalFunding::load(&store, &f.d.scope, closing, f.review, 2, now)
}

fn unused_replacement(f: &Joint) -> Readmission {
    Readmission::Replacement {
        kind: Retirement::Unused,
        history: crate::orchestration::budget_cycles::restricted::ReplacementHistory::JointExit(2),
        leaving: f.payers[1].alias().as_bytes().try_into().unwrap(),
    }
}

#[test]
fn r3062_full_roster_review_requires_exit_before_its_read_time() {
    let f = partial(false, 2);
    let before = status(&f.d);
    let now = before["resetAtMs"].as_i64().unwrap() + 1;
    let original = review_original(&f, now).unwrap();
    let s = f.d.owner.store_guard().unwrap();
    let mode = unused_replacement(&f);
    let check = || original.readmit(&s, now, mode);
    assert!(check().is_ok());
    for payer in &f.payers {
        s.conn.execute_batch("SAVEPOINT future_source").unwrap();
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE fenced_dispatch_exits SET confirmed_at_ms=?1 WHERE dispatch_id=?2",
                    params![now + 1, payer.dispatch],
                )
                .unwrap(),
            1
        );
        assert!(s.has_fenced_exit_proof(&payer.dispatch).unwrap());
        assert!(check().is_err());
        s.conn
            .execute_batch("ROLLBACK TO future_source; RELEASE future_source")
            .unwrap();
        assert!(check().is_ok());
    }
    drop(s);
    assert_eq!(status(&f.d), before);
}

#[test]
fn r3063_unused_original_needs_binding_inside_its_dispatch_lifetime() {
    let f = partial(false, 2);
    let before = status(&f.d);
    let now = before["resetAtMs"].as_i64().unwrap() + 1;
    let original = review_original(&f, now).unwrap();
    let s = f.d.owner.store_guard().unwrap();
    let mode = unused_replacement(&f);
    let check = || original.readmit(&s, now, mode);
    assert!(check().is_ok()); // existing pre-creation pin remains valid
    let dispatch = &f.payers[2].dispatch;
    let (created, terminal): (i64, i64) = s
        .conn
        .query_row(
            "SELECT d.created_at,f.confirmed_at_ms FROM dispatches d
         JOIN fenced_dispatch_exits f ON f.dispatch_id=d.id WHERE d.id=?1",
            [dispatch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    // Keep the actual immutability guard. Detect the malformed historical
    // projection only on a disposable copy inside a rolled-back savepoint.
    let error = s
        .conn
        .execute(
            "UPDATE main.billing_identities SET verified_at_ms=?1 WHERE dispatch_id=?2",
            params![created - 1, dispatch],
        )
        .unwrap_err();
    assert_eq!(error.to_string(), "immutable billing identity");
    s.conn
        .execute_batch(
            "SAVEPOINT copied_binding;
        CREATE TEMP TABLE billing_identities AS SELECT * FROM main.billing_identities;",
        )
        .unwrap();
    assert!(check().is_ok());
    for invalid in [created - 1, terminal + 1] {
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE temp.billing_identities SET verified_at_ms=?1 WHERE dispatch_id=?2",
                    params![invalid, dispatch],
                )
                .unwrap(),
            1
        );
        assert!(check().is_err(), "a binding outside its actual lifetime");
    }
    for valid in [created, terminal] {
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE temp.billing_identities SET verified_at_ms=?1 WHERE dispatch_id=?2",
                    params![valid, dispatch],
                )
                .unwrap(),
            1
        );
        assert!(
            check().is_ok(),
            "equal milliseconds and original pre-pin remain valid"
        );
    }
    s.conn
        .execute_batch("ROLLBACK TO copied_binding; RELEASE copied_binding")
        .unwrap();
    assert!(check().is_ok());
    drop(s);
    assert_eq!(status(&f.d), before);
}

#[test]
fn r3064_settled_original_needs_a_real_ordered_terminal_boundary() {
    let f = partial(false, 2);
    let before = status(&f.d);
    let now = before["resetAtMs"].as_i64().unwrap() + 1;
    let original = review_original(&f, now).unwrap();
    let s = f.d.owner.store_guard().unwrap();
    let mode = unused_replacement(&f);
    let check = || original.readmit(&s, now, mode);
    let dispatch = &f.payers[2].dispatch;
    let binding: i64 = s
        .conn
        .query_row(
            "SELECT verified_at_ms FROM billing_identities WHERE dispatch_id=?1",
            [dispatch],
            |r| r.get(0),
        )
        .unwrap();
    s.conn.execute_batch("SAVEPOINT settled_source").unwrap();
    // Model an original ordinary terminal row, not a second exit proof.
    assert_eq!(
        s.conn
            .execute(
                "DELETE FROM fenced_dispatch_exits WHERE dispatch_id=?1",
                [dispatch]
            )
            .unwrap(),
        1
    );
    assert_eq!(
        s.conn
            .execute(
                "UPDATE dispatches SET state='settled',outcome='failed',fenced_at=NULL,settled_at=?1 WHERE id=?2",
                params![binding, dispatch],
            )
            .unwrap(),
        1
    );
    assert!(check().is_ok());
    for invalid in [None, Some(binding - 1), Some(now + 1)] {
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE dispatches SET settled_at=?1 WHERE id=?2",
                    params![invalid, dispatch]
                )
                .unwrap(),
            1
        );
        assert!(check().is_err());
    }
    assert_eq!(
        s.conn
            .execute(
                "UPDATE dispatches SET settled_at=?1 WHERE id=?2",
                params![now, dispatch]
            )
            .unwrap(),
        1
    );
    assert!(check().is_ok());
    s.conn
        .execute_batch("ROLLBACK TO settled_source; RELEASE settled_source")
        .unwrap();
    assert!(check().is_ok());
    drop(s);
    assert_eq!(status(&f.d), before);
}

#[test]
fn r3065_future_exit_does_not_invalidate_readable_allocation_or_grant_new_return() {
    let f = partial(false, 2);
    let before = status(&f.d);
    let closing = before["resetAtMs"].as_i64().unwrap();
    let now = closing + 1;
    let original = review_original(&f, now).unwrap();
    let s = f.d.owner.store_guard().unwrap();
    let check = || original.readmit(&s, now, Readmission::Remaining(2));
    let returned = check().unwrap();
    assert_eq!(returned.len(), 1);
    assert_eq!(returned[0].0.account_alias, f.payers[2].alias());
    assert_eq!(returned[0].1.capacity().unwrap(), 250);
    s.conn
        .execute_batch("SAVEPOINT late_exit_readable_grant")
        .unwrap();
    assert_eq!(
        s.conn
            .execute(
                "UPDATE fenced_dispatch_exits SET confirmed_at_ms=?1 WHERE dispatch_id=?2",
                params![now + 1, f.payers[2].dispatch],
            )
            .unwrap(),
        1
    );
    assert!(s.has_fenced_exit_proof(&f.payers[2].dispatch).unwrap());
    assert!(check().is_err());
    // The allocation itself is still a valid historical grant. It does
    // not create a fresh readmission or justify a later role attribution.
    assert!(OriginalFunding::load(&s, &f.d.scope, closing, f.review, 2, now,).is_ok());
    s.conn
        .execute_batch("ROLLBACK TO late_exit_readable_grant; RELEASE late_exit_readable_grant")
        .unwrap();
    assert!(check().is_ok());
    drop(s);
    assert_eq!(status(&f.d), before);
}
