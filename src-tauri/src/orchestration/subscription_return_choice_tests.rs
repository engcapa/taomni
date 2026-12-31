//! Choosing a proper subset is a new, single-use review. No alias or amount
//! supplied by the renderer may substitute for the original signed evidence.
use super::*;

#[path = "subscription_rejoined_tests.rs"]
mod rejoined;
#[path = "subscription_return_series_tests.rs"]
mod series;

fn malformed_renewal(op: Value) {
    let action = json!({"type":"restrictedRenewal","operation":op});
    let request = json!({"generation":"generation-a","action":action});
    assert!(serde_json::from_value::<Request>(request).is_err());
}

fn request(full: &Value, names: Value) -> Value {
    json!({"type":"narrowReadmission","ticket":full["ticket"],"review":full["review"],
        "readmittedAccounts":names})
}

fn subset(f: &Joint, full: &Value, names: &[String]) -> Value {
    let reply = renewal(&f.d, request(full, json!(names))).unwrap();
    assert_eq!(reply.as_object().unwrap().len(), 8);
    assert_eq!(reply["status"], "narrowed");
    assert_eq!(reply["ticket"], full["ticket"]);
    assert_eq!(reply["groupReview"], full["review"]);
    assert_ne!(reply["review"], full["review"]);
    assert_eq!(reply["terms"], full["terms"]);
    assert_eq!(reply["readmittedAccounts"], json!(names));
    let mut rows = full["consents"].clone();
    rows.as_array_mut().unwrap().retain(|row| {
        row.get("original").is_none()
            || names
                .iter()
                .any(|key| row["original"]["accountAlias"] == key.as_str())
    });
    assert_eq!(reply["consents"], rows);
    let mut op = full.clone();
    for field in ["review", "groupReview", "readmittedAccounts", "consents"] {
        op[field] = reply[field].clone();
    }
    op
}

#[test]
fn r1286_a_returning_payer_keeps_only_its_prior_balance_without_restoring_the_omitted_limit() {
    let f = mixed(3);
    let before = status(&f.d);
    let full = approve_group(&f, 457);
    let op = subset(&f, &full, &[f.payers[1].alias()]);
    assert_eq!(
        op["consents"][1]["original"]["earlier"]["remainingNano"],
        "237"
    );
    assert_eq!(status(&f.d), before);
    assert!(renewal(&f.d, full).is_err());
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["budget"]["limitNano"], "457");
    assert_eq!(receipt["budget"]["historicalSettledNano"], "43");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert!(receipt.get("readmittedAccount").is_none());
    for field in [
        "ticket",
        "review",
        "groupReview",
        "readmittedAccounts",
        "consents",
    ] {
        assert_eq!(receipt[field], op[field]);
    }
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1286_a_returning_unused_policy_cannot_borrow_from_an_absent_paid_member() {
    let f = mixed(3);
    let names = [f.payers[2].alias()];
    let before = status(&f.d);
    let full = approve_group(&f, 471);
    assert!(renewal(&f.d, request(&full, json!(names))).is_err());
    assert!(renewal(&f.d, full).is_err());
    assert_eq!(status(&f.d), before);
    let op = subset(&f, &approve_group(&f, 470), &names);
    assert_eq!(op["consents"][1]["type"], "readmit");
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["historicalSettledNano"], "43");
    let mut s = f.d.owner.store_guard().unwrap();
    for (index, amount, allowed) in [(1, 1, false), (2, 251, false), (2, 250, true)] {
        let payer = &f.payers[index];
        assert_eq!(
            reserve(
                &mut s,
                &f.d.scope,
                &payer.scope(&f.d.run),
                &format!("reserve-{index}-{amount}"),
                payer.identity.clone(),
                &"a".repeat(64),
                amount,
            )
            .is_ok(),
            allowed
        );
    }
    assert_eq!(
        s.query_budget_status(&f.d.scope).unwrap().reserved_nano,
        "250"
    );
}

#[test]
fn r1286_reduction_rejects_duplicates_reordering_substitutions_and_the_original_group() {
    let f = mixed(4);
    let before = status(&f.d);
    let keys = aliases(&f);
    for bad in [
        json!([]),
        json!([keys[1], keys[1]]),
        json!([keys[2], keys[0]]),
        json!([f.payers[0].alias()]),
        json!(keys),
        json!([keys[0], "unknown"]),
        json!([keys[1], ""]),
    ] {
        let full = approve_group(&f, 200);
        assert!(renewal(&f.d, request(&full, bad.clone())).is_err(), "{bad}");
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1286_narrowing_is_bound_to_the_original_ticket_and_may_not_be_repeated() {
    let f = mixed(4);
    let full = approve_group(&f, 200);
    let keys = aliases(&f);
    for key in ["review", "ticket"] {
        let mut substituted = request(&full, json!([keys[0]]));
        substituted[key] = json!("f".repeat(64));
        assert!(renewal(&f.d, substituted).is_err());
    }
    let op = subset(&f, &full, &keys[..2]);
    for prior in [&op, &full] {
        assert!(renewal(&f.d, request(prior, json!([keys[0]]))).is_err());
    }
    let cancel = json!({"type":"cancel","ticket":full["ticket"]});
    assert_eq!(renewal(&f.d, cancel).unwrap()["status"], "cancelled");
    assert!(renewal(&f.d, op).is_err());
    assert!(renewal(&f.d, full).is_err());
}

#[test]
fn r1286_confirm_requires_both_reviews_and_the_exact_reduced_consents_even_with_one_return() {
    let f = mixed(3);
    let before = status(&f.d);
    let full = approve_group(&f, 457);
    let op = subset(&f, &full, &[f.payers[1].alias()]);
    for n in 0..9 {
        let mut wrong = op.clone();
        match n {
            0 => {
                wrong.as_object_mut().unwrap().remove("groupReview");
            }
            1 => wrong["groupReview"] = op["review"].clone(),
            2 => wrong["review"] = full["review"].clone(),
            3 => wrong["readmittedAccounts"] = json!([f.payers[2].alias()]),
            4 => wrong["readmittedAccount"] = json!(f.payers[1].alias()),
            5 => wrong["consents"] = full["consents"].clone(),
            6 => wrong["consents"][1]["original"]["earlier"]["remainingNano"] = json!("238"),
            7 => wrong["terms"]["limitNano"] = json!("200"),
            _ => wrong["readmittedAccounts"] = full["readmittedAccounts"].clone(),
        }
        assert!(renewal(&f.d, wrong).is_err(), "mutation {n}");
        assert_eq!(status(&f.d), before);
    }
    assert_eq!(renewal(&f.d, op).unwrap()["status"], "applied");
}

#[test]
fn r1286_omitted_member_evidence_is_rechecked_before_the_smaller_review() {
    let f = mixed(3);
    let full = approve_group(&f, 457);
    let before = status(&f.d);
    assert_eq!(
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
                []
            )
            .unwrap(),
        1
    );
    assert!(renewal(&f.d, request(&full, json!([f.payers[1].alias()]))).is_err());
    assert!(renewal(&f.d, full).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1286_changing_an_omitted_limit_inside_the_write_rolls_back_the_reduced_grant() {
    let f = mixed(3);
    let before = status(&f.d);
    let op = subset(&f, &approve_group(&f, 457), &[f.payers[1].alias()]);
    f.d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER change_omitted AFTER INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-c|%' AND state='policy'; END;"
    ).unwrap();
    assert!(renewal(&f.d, op).is_err());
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
        3
    );
}

#[test]
fn r1286_nonadjacent_choices_from_a_seven_account_offer_keep_the_original_expiry_and_order() {
    let f = mixed(7);
    let keys = aliases(&f);
    let chosen = [keys[0].clone(), keys[2].clone(), keys[5].clone()];
    let preview = inspect(&f.d, group(&f, 957)).unwrap();
    let mut full = confirm(&preview);
    full["readmittedAccounts"] = json!(keys);
    let reply = renewal(&f.d, request(&full, json!(chosen))).unwrap();
    assert_eq!(reply["validUntilMs"], preview["validUntilMs"]);
    assert_eq!(reply["readmittedAccounts"], json!(chosen));
    for field in ["review", "groupReview", "readmittedAccounts", "consents"] {
        full[field] = reply[field].clone();
    }
    let result = renewal(&f.d, full).unwrap();
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 4);
    assert_eq!(result["consents"].as_array().unwrap().len(), 4);
    assert_eq!(result["readmittedAccounts"], json!(chosen));
}
