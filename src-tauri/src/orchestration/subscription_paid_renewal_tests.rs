//! A partly used account remains open after the local direct run period
//! ends. All turns are settled by the production signed invoice reader.
use super::*;
use crate::orchestration::billing_receipts::entitlement::issue_test_limit;
use sha2::{Digest, Sha256};

#[path = "subscription_predecessor_tests.rs"]
mod predecessor;

fn paid(turns: usize) -> (Data, String) {
    seed_paid(turns, false)
}

fn seed_paid(turns: usize, restricted: bool) -> (Data, String) {
    let f = Fixture::new();
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("profile");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let end = now_ms() + 600_000;
    let reset = end - 60_000;
    let mut run = String::new();
    let mut scope = String::new();
    let identity: Identity = serde_json::from_value(f.identity()).unwrap();
    let issuer = hex::encode(Sha256::digest(
        json!([
            "taomni.subscription.issuer-alias.v1",
            "generation-a",
            "claude-code",
            "test"
        ])
        .to_string()
        .as_bytes(),
    ));
    let participant = json!({"accountAlias":identity.account_alias("generation-a"),"provider":"claude-code",
        "issuerAlias":&issuer[..16],"planId":"monthly","revision":"1","endMs":end});
    let dispatch = owner
        .commit(|s| {
            if restricted {
                let (actual, id) = predecessor::first_cycle(s, identity, &participant, reset)?;
                scope = format!("run:{actual}");
                run = actual;
                return Ok(id);
            }
            let (id, epoch) = seed_with_policy(s, &f, true, "session", false, |s, actual| {
                s.conn
                    .execute(
                        "UPDATE runs SET coordinator_principal='desktop-human' WHERE id=?1",
                        [actual],
                    )
                    .unwrap();
                run = actual.to_owned();
                scope = format!("run:{actual}");
                s.set_budget_policy(&scope, 50000, Some(200), 101).unwrap();
                issue_test_limit(s, actual, identity, &participant, reset, 101, "250").unwrap();
            });
            s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)?;
            Ok(id)
        })
        .unwrap();
    let cap = build_budget_scope_key("verified-a", "claude-code", "local", &run, Some(reset));
    let mut first = report(&f, &dispatch);
    first["cycleEndMs"] = json!(end);
    let d = Data {
        f,
        owner,
        run,
        scope,
        previous: first.clone(),
        next: first,
        _folder: folder,
    };
    attest(&d, &dispatch, &d.f.identity());
    d.owner
        .commit(|s| {
            for i in 1..=turns {
                let mut bill = d.f.invoice(&dispatch);
                if i > 1 {
                    let turn = format!("turn-{i}");
                    let native = format!("native-{i}");
                    let receipt = format!("bill-{i}");
                    if restricted {
                        s.reserve_budget_turn(&cap, &dispatch, &turn, Some(20), true, 104)?;
                        with_test_claim(&dispatch, account(&d), "a".repeat(64), || {
                            s.reserve_budget_turn(&d.scope, &dispatch, &turn, Some(20), true, 104)
                        })?;
                    } else {
                        s.reserve_budget_turn(&d.scope, &dispatch, &turn, Some(20), true, 104)?;
                        s.reserve_budget_turn(&cap, &dispatch, &turn, Some(20), true, 104)?;
                    }
                    s.record_reservation_request_link(
                        &dispatch,
                        &turn,
                        Some(&turn),
                        Some(&native),
                        Some(&receipt),
                        104,
                    )?;
                    bill["reservationTurnId"] = json!(turn);
                    bill["nativeTurn"] = json!(native);
                    bill["receiptId"] = json!(receipt);
                }
                bill["cycleEndMs"] = json!(end);
                bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
                bill["totalNano"] = json!("10");
                s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
            }
            s.settle_dispatch_budgets(&dispatch, "unknown", 110)?;
            s.reconcile_dispatch_budgets_from_ledger(&dispatch, 111)?;
            assert_eq!(
                s.query_budget_status(&cap)?.settled_nano,
                (10 * turns).to_string()
            );
            Ok(())
        })
        .unwrap();
    if restricted {
        d.install(&covered(d.previous.clone(), turns * 7));
        assert_eq!(status(&d)["settledNano"], (turns * 10).to_string());
        return (d, cap);
    }
    let mut other = staggered(&d, "codex", "other", "verified-b");
    other.prior = covered(other.prior, 7);
    other.settle(&d).unwrap();
    d.install(&covered(d.previous.clone(), turns * 7));
    d.install(&other.prior);
    assert_eq!(status(&d)["settledNano"], (turns * 10 + 20).to_string());
    assert_eq!(row(&compare(&d), "claude-code")["state"], "running");
    (d, cap)
}

fn amount(d: &Data, nano: u128) -> Value {
    let mut start = offer(d);
    start["terms"]["limitNano"] = json!(nano.to_string());
    start
}

fn active(view: &Value) -> usize {
    view["consents"]
        .as_array()
        .unwrap()
        .iter()
        .position(|c| c["type"] == "continue")
        .unwrap()
}

#[test]
fn r751_a_paid_current_account_contributes_only_its_verified_remaining_dollars() {
    let (d, cap) = paid(2);
    assert!(inspect(&d, amount(&d, 231)).is_err());
    assert!(preview_limit(&d, start(&d, true)).is_err());
    let before = status(&d);
    let preview = inspect(&d, amount(&d, 230)).unwrap();
    let consent = &preview["consents"][active(&preview)];
    assert_eq!(consent["limitNano"], "250");
    assert_eq!(consent["settledNano"], "20");
    assert_eq!(consent["remainingNano"], "230");
    assert_eq!(consent["turns"], 2);
    assert!(consent.get("scopeKey").is_none());
    assert_eq!(before, status(&d));
    let result = activate(&d, &preview);
    assert_eq!(result["budget"]["historicalSettledNano"], "40");
    assert_eq!(result["budget"]["limitNano"], "230");
    let mut s = d.owner.store_guard().unwrap();
    let identity = account(&d);
    let proof = "a".repeat(64);
    let prior = s.query_budget_status(&cap).unwrap();
    assert_eq!(prior.settled_nano, "20");
    assert_eq!(prior.limit_nano, "250");
    assert_eq!(prior.reset_at_ms, consent["resetAtMs"].as_i64());
    assert!(
        reserve(
            &mut s,
            &d.scope,
            &cap,
            "over",
            identity.clone(),
            &proof,
            231
        )
        .is_err()
    );
    reserve(&mut s, &d.scope, &cap, "exact", identity, &proof, 230).unwrap();
    assert_eq!(
        s.query_budget_status(&cap).unwrap().total_committed_nano,
        "250"
    );
    assert_eq!(
        s.query_budget_status(&d.scope)
            .unwrap()
            .total_committed_nano,
        "230"
    );
}

#[test]
fn r751_owner_must_confirm_the_exact_paid_amount_turn_count_and_remaining_amount() {
    let (d, _) = paid(2);
    let preview = inspect(&d, offer(&d)).unwrap();
    let i = active(&preview);
    for (key, value) in [
        ("turns", json!(1)),
        ("limitNano", json!("251")),
        ("settledNano", json!("21")),
        ("remainingNano", json!("229")),
        ("resetAtMs", json!(1)),
        ("reference", json!("b".repeat(64))),
    ] {
        let mut op = confirm(&preview);
        op["consents"][i][key] = value;
        assert!(renewal(&d, op).is_err(), "{key}");
        d.original();
    }
    let mut op = confirm(&preview);
    let old = op["consents"][i].as_object_mut().unwrap();
    for key in ["turns", "remainingNano", "settledNano"] {
        old.remove(key);
    }
    old.insert("type".into(), json!("include"));
    assert!(renewal(&d, op).is_err());
    activate(&d, &preview);
}

#[test]
fn r751_missing_or_reassigned_settlement_and_equal_aggregate_substitution_block_use() {
    let (d, _) = paid(2);
    let preview = inspect(&d, offer(&d)).unwrap();
    mutation(
        &d,
        "UPDATE budget_reservations SET settled_nano=CASE turn_id WHEN 'turn-1' THEN '11' ELSE '9' END WHERE state='settled' AND scope_key GLOB 'acct:*'",
    );
    assert!(renewal(&d, confirm(&preview)).is_err());
    assert!(inspect(&d, offer(&d)).is_err());
    d.original();
    mutation(
        &d,
        "UPDATE budget_reservations SET settled_nano='10',turn_id='other-'||turn_id WHERE state='settled' AND scope_key GLOB 'acct:*'",
    );
    assert!(inspect(&d, offer(&d)).is_err());
    d.original();
    mutation(
        &d,
        "DELETE FROM budget_reservations WHERE turn_id='other-turn-2' AND scope_key GLOB 'acct:*'",
    );
    assert!(inspect(&d, offer(&d)).is_err());
    d.original();
}

#[test]
fn r751_corrections_after_approval_freeze_new_turns_and_never_create_free_capacity() {
    let (d, cap) = paid(1);
    let preview = inspect(&d, offer(&d)).unwrap();
    activate(&d, &preview);
    for change in ["9", "11"] {
        let mut s = d.owner.store_guard().unwrap();
        s.conn.execute("UPDATE budget_reservations SET settled_nano=?1 WHERE state='settled' AND scope_key=?2",
            params![change,cap]).unwrap();
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &cap,
                "tamper",
                account(&d),
                &"a".repeat(64),
                3
            )
            .is_err()
        );
        assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
        assert_eq!(s.query_budget_status(&d.scope).unwrap().reserved_nano, "0");
    }
}

#[test]
fn r751_a_change_during_archive_aborts_rollover_and_its_account_side_effects() {
    let (d, cap) = paid(1);
    let preview = inspect(&d, offer(&d)).unwrap();
    d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER alter_coverage AFTER INSERT ON budget_cycle_rollovers
         BEGIN UPDATE budget_reservations SET settled_nano='6' WHERE state='settled' AND scope_key GLOB 'acct:*'; END;"
    ).unwrap();
    assert!(renewal(&d, confirm(&preview)).is_err());
    d.original();
    let s = d.owner.store_guard().unwrap();
    assert_eq!(s.query_budget_status(&cap).unwrap().settled_nano, "10");
    let count: i64 = s
        .conn
        .query_row("SELECT count(*) FROM budget_cycle_rollovers", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}
