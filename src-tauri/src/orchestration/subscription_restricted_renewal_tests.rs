//! Disposable SQLite budgets and signed reports. No actual provider login.
use super::*;
use crate::orchestration::{
    billing_admission::with_test_claim, budget_cycles::restricted::check_source,
    store::OrchestrationStore,
};

#[path = "subscription_paid_renewal_tests.rs"]
mod paid;

const DECISION: &str = "budget.restricted.renewal.v1";

fn renewal(d: &Data, op: Value) -> Response {
    call(&d.owner, json!({"type":"restrictedRenewal","operation":op}))
}

fn offer(d: &Data) -> Value {
    let mut start = begin_read(d);
    start["terms"] =
        json!({"limitNano":"40","resetAtMs":d.next["cycleEndMs"].as_i64().unwrap()-120_000});
    start
}

fn inspect(d: &Data, start: Value) -> Response {
    let mut page = renewal(d, start)?;
    for _ in 0..64 {
        if page["status"] != "scanning" {
            break;
        }
        assert!(page.get("accounts").is_none() && page.get("review").is_none());
        page = renewal(d, advance_limit(&page))?;
    }
    assert_eq!(page["status"], "review");
    Ok(page)
}

fn confirm(view: &Value) -> Value {
    let mut op = json!({"type":"confirm","ticket":view["ticket"],"review":view["review"],
        "scopeKey":view["scopeKey"],"renewalReview":view["renewalReview"],
        "terms":view["terms"],"consents":view["consents"],"confirmed":true,"restrictDispatch":true});
    if let Some(review) = view.get("previousFunding") {
        op["previousFunding"] = review.clone();
    }
    op
}

fn ready(n: usize) -> (Data, String, Value) {
    let (d, _) = disjoint(n);
    let account = exact(&d, &apply_new(&d));
    let preview = inspect(&d, offer(&d)).unwrap();
    (d, account, preview)
}

fn activate(d: &Data, preview: &Value) -> Value {
    let op = confirm(preview);
    let r = renewal(d, op.clone()).unwrap();
    assert_eq!(r["status"], "applied");
    assert_eq!(r["consents"], preview["consents"]);
    assert_eq!(r["terms"], preview["terms"]);
    assert_eq!(r["budget"]["restrictedFunding"]["accounts"], 1);
    assert_eq!(
        r["budget"]["restrictedFunding"]["review"],
        preview["review"]
    );
    assert_eq!(
        r["budget"]["restrictedFunding"]["resetAtMs"],
        preview["terms"]["resetAtMs"]
    );
    assert!(renewal(d, op).is_err());
    r
}

fn account(d: &Data) -> Identity {
    serde_json::from_value(d.f.identity()).unwrap()
}

fn reserve(
    s: &mut OrchestrationStore,
    scope: &str,
    cap: &str,
    id: &str,
    login: Identity,
    proof: &str,
    amount: u128,
) -> Result<(), OrchestrationError> {
    with_test_claim(id, login, proof.into(), || {
        s.atomic(|s| {
            s.reserve_budget_turn(cap, id, "turn-1", Some(amount), true, now_ms())?;
            s.reserve_budget_turn(scope, id, "turn-1", Some(amount), true, now_ms())?;
            Ok(())
        })
    })
}

#[test]
fn r726_original_account_and_run_reserve_one_paid_turn_and_reject_unpaired_or_excess_usage() {
    let (d, cap, preview) = ready(1);
    let receipt = activate(&d, &preview);
    let current = status(&d);
    assert_eq!(current, receipt["budget"]);
    assert_eq!(current["limitNano"], "40");
    assert_eq!(current["settledNano"], "0");
    assert_eq!(current["historicalSettledNano"], "30");
    assert_eq!(current["closedPeriods"][0]["closingSettledNano"], "30");
    let identity = account(&d);
    let witness = "a".repeat(64);
    let mut s = d.owner.store_guard().unwrap();
    assert!(
        with_test_claim("alone", identity.clone(), witness.clone(), || s
            .reserve_budget_turn(
                &d.scope,
                "alone",
                "turn-1",
                Some(3),
                true,
                now_ms()
            ))
        .is_err()
    );
    assert!(
        s.reserve_budget_turn(&d.scope, "plain", "turn-1", Some(3), true, now_ms())
            .is_err()
    );
    reserve(
        &mut s,
        &d.scope,
        &cap,
        "paid",
        identity.clone(),
        &witness,
        35,
    )
    .unwrap();
    for scope in [&d.scope, &cap] {
        let item = s.query_budget_status(scope).unwrap();
        assert_eq!(item.reserved_nano, "35");
        assert!(
            s.settle_budget_turn(scope, "paid", "turn-1", 35, "settled", now_ms())
                .unwrap()
        );
    }
    assert!(
        reserve(
            &mut s,
            &d.scope,
            &cap,
            "excess",
            identity.clone(),
            &witness,
            6
        )
        .is_err()
    );
    assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
    // Both budgets can warn without losing the original issuance identity.
    reserve(&mut s, &d.scope, &cap, "remaining", identity, &witness, 5).unwrap();
    for scope in [&d.scope, &cap] {
        let item = s.query_budget_status(scope).unwrap();
        assert_eq!(item.total_committed_nano, "40");
        assert!(item.warned_80);
    }
}

#[test]
fn r726_a_local_or_borrowed_identity_cannot_charge_a_rebuilt_cycle() {
    let (d, cap, preview) = ready(1);
    activate(&d, &preview);
    let mut s = d.owner.store_guard().unwrap();
    for field in [
        "account",
        "provider",
        "proof",
        "witness",
        "instance",
        "generation",
        "issuer",
    ] {
        let mut login = account(&d);
        let mut proof = "a".repeat(64);
        match field {
            "account" => login.account = "verified-b".into(),
            "provider" => login.provider = "codex".into(),
            "proof" => login.proof_id = "another".into(),
            "witness" => proof = "b".repeat(64),
            "instance" => login.instance = "another".into(),
            "generation" => login.generation += 1,
            _ => login.issuer = "other".into(),
        }
        assert!(
            reserve(&mut s, &d.scope, &cap, "borrowed", login, &proof, 4).is_err(),
            "{field}"
        );
        assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
    }
    let task: String = s
        .conn
        .query_row(
            "SELECT id FROM tasks WHERE run_id=?1 LIMIT 1",
            [&d.run],
            |r| r.get(0),
        )
        .unwrap();
    let scopes = [d.scope.clone(), cap.clone()];
    let gate = |origin: &[String], automation: &[String], explicit: Option<&str>, managed: bool| {
        check_source(
            &s,
            &task,
            "not-started",
            &scopes,
            origin,
            automation,
            explicit,
            managed,
            now_ms(),
        )
    };
    assert!(gate(&[], &[], None, true).is_ok());
    assert!(gate(&[], &[], None, false).is_err());
    assert!(gate(&[], &[], Some("run:other"), true).is_err());
    assert!(gate(&[d.scope.clone()], &[], None, true).is_err());
    assert!(gate(&[], &[d.run.clone()], None, true).is_err());
    assert!(
        check_source(
            &s,
            &task,
            "not-started",
            &[cap],
            &[],
            &[],
            None,
            true,
            now_ms()
        )
        .is_err()
    );
}

#[test]
fn r726_each_ended_participant_is_excluded_and_every_active_limit_is_bound_to_one_confirmation() {
    let (d, _, preview) = ready(1);
    let yes = confirm(&preview);
    let consents = preview["consents"].as_array().unwrap();
    assert_eq!(consents.len(), 2);
    let active = consents
        .iter()
        .position(|x| x["type"] == "include")
        .unwrap();
    assert_eq!(
        consents[active]["accountAlias"],
        row(&preview, "claude-code")["accountAlias"]
    );
    assert_eq!(consents[active]["limitNano"], "45");
    assert_eq!(consents[1 - active]["type"], "exclude");
    assert!(consents[1 - active].get("limitNano").is_none());
    for key in [
        "review",
        "scopeKey",
        "renewalReview",
        "confirmed",
        "restrictDispatch",
        "terms",
        "consents",
        "alias",
        "order",
        "amount",
        "end",
        "reference",
    ] {
        let mut bad = yes.clone();
        match key {
            "confirmed" | "restrictDispatch" => bad[key] = json!(false),
            "consents" => bad[key] = json!([consents[active]]),
            "alias" => {
                bad["consents"][1 - active]["accountAlias"] =
                    consents[active]["accountAlias"].clone()
            }
            "order" => bad["consents"].as_array_mut().unwrap().reverse(),
            "reference" => bad["consents"][active]["reference"] = json!("0".repeat(64)),
            "amount" => bad["consents"][active]["limitNano"] = json!("46"),
            "end" => bad["consents"][active]["resetAtMs"] = preview["terms"]["resetAtMs"].clone(),
            "terms" => bad["terms"]["limitNano"] = json!("39"),
            _ => bad[key] = json!("0".repeat(64)),
        }
        assert!(renewal(&d, bad).is_err(), "{key}");
        d.original();
    }
    activate(&d, &preview);
}

#[test]
fn r726_existing_ordinary_limits_expired_reports_or_noncanonical_amounts_are_not_approvable() {
    let (d, _) = disjoint(1);
    assert!(inspect(&d, offer(&d)).is_err());
    apply_new(&d);
    let start = offer(&d);
    for amount in ["0", "-3", "01", "0.20", "46", "1000000000000000000"] {
        let mut bad = start.clone();
        bad["terms"]["limitNano"] = json!(amount);
        assert!(inspect(&d, bad).is_err());
    }
    for date in [now_ms(), d.next["cycleEndMs"].as_i64().unwrap()] {
        let mut bad = start.clone();
        bad["terms"]["resetAtMs"] = json!(date);
        assert!(inspect(&d, bad).is_err());
    }
    d.original();
    let (different, _, _, _) = data(1);
    assert!(inspect(&different, offer(&different)).is_err());
    let (current, _) = ready_data();
    assert!(inspect(&current, offer(&current)).is_err());
}

#[test]
fn r726_every_signature_and_original_policy_is_rechecked_after_individual_consent() {
    for reason in ["issued", "issuer", "login", "withdraw", "written", "hold"] {
        let (d, cap, preview) = ready(1);
        let yes = confirm(&preview);
        match reason {
            "issued" => {
                let mut updated = d.next.clone();
                updated["revision"] = json!(2);
                d.install(&updated);
            }
            "issuer" => d.f.pin(true),
            "login" => mutation(
                &d,
                "DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*'",
            ),
            "withdraw" => {
                issue(
                    &d,
                    accept_limit(&preview_limit(&d, start(&d, true)).unwrap()),
                )
                .unwrap();
            }
            "written" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .set_budget_policy(&cap, 45, None, now_ms())
                    .unwrap();
            }
            _ => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .reserve_budget_turn(&cap, "counter", "turn-1", Some(5), true, now_ms())
                    .unwrap();
            }
        }
        assert!(renewal(&d, yes.clone()).is_err(), "{reason}");
        assert!(renewal(&d, yes).is_err());
        d.original();
    }
}

#[test]
fn r726_paging_cancellation_separate_ticket_families_and_lock_never_authorize_a_write() {
    let (d, _, preview) = ready(18);
    assert_eq!(preview["checked"], 19);
    assert!(issue(&d, json!({"type":"cancel","ticket":preview["ticket"]})).is_err());
    assert!(read(&d, json!({"type":"cancel","ticket":preview["ticket"]})).is_err());
    let op = offer(&d);
    let first = renewal(&d, op.clone()).unwrap();
    assert!(renewal(&d, confirm(&preview)).is_err());
    let page = renewal(&d, advance_limit(&first)).unwrap();
    assert_eq!(page["checked"], 16);
    assert!(page.get("review").is_none());
    assert!(renewal(&d, advance_limit(&first)).is_err());
    assert!(renewal(&d, json!({"type":"cancel","ticket":first["ticket"]})).is_ok());
    assert!(renewal(&d, advance_limit(&page)).is_err());
    let fresh = inspect(&d, op).unwrap();
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    let req = || request(json!({"type":"restrictedRenewal","operation":confirm(&fresh)}));
    assert!(execute(&d.owner, "detached", epoch, req()).is_err());
    d.owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(&d.owner, "main", epoch, req()).is_err());
    d.original();
}

#[test]
fn r726_failed_audit_or_renewal_event_rolls_back_every_baseline_and_leaves_no_authorization() {
    let (d, _) = disjoint(1);
    apply_new(&d);
    for table in [
        "budget_cycle_rollovers",
        "budget_cycle_baselines",
        "audit_log",
        "events",
    ] {
        let preview = inspect(&d, offer(&d)).unwrap();
        mutation(
            &d,
            &format!(
                "CREATE TRIGGER deny_restricted BEFORE INSERT ON {table}
             BEGIN SELECT RAISE(ABORT,'abort approval'); END;"
            ),
        );
        let yes = confirm(&preview);
        assert!(renewal(&d, yes.clone()).is_err());
        mutation(&d, "DROP TRIGGER deny_restricted");
        assert!(renewal(&d, yes).is_err());
        d.original();
        assert!(
            d.owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers)
             AND NOT EXISTS(SELECT 1 FROM budget_cycle_baselines)
             AND NOT EXISTS(SELECT 1 FROM audit_log WHERE policy=?1)",
                    [DECISION],
                    |r| r.get::<_, bool>(0)
                )
                .unwrap()
        );
    }
    activate(&d, &inspect(&d, offer(&d)).unwrap());
}

#[test]
fn r726_an_active_restriction_survives_backup_without_reissuing_the_private_receipt() {
    let (d, cap, preview) = ready(1);
    let ack = activate(&d, &preview);
    let path = d._folder.path().join("limited-copy.db");
    {
        let mut s = d.owner.store_guard().unwrap();
        assert!(s.set_budget_policy(&cap, 45, None, now_ms()).is_err());
        assert!(s.set_budget_policy(&d.scope, 400, None, now_ms()).is_err());
        let raw: String = s
            .conn
            .query_row(
                "SELECT restricted_funding_json FROM budget_cycle_rollovers WHERE scope_key=?1",
                [&d.scope],
                |r| r.get(0),
            )
            .unwrap();
        for forbidden in [
            "acct:",
            "verified-a",
            "verified-b",
            "proof-",
            "signatureHex",
            "provider.witness",
        ] {
            assert!(!raw.contains(forbidden) && !ack.to_string().contains(forbidden));
        }
        s.backup_to_path(&path).unwrap();
    }
    let mut restored = OrchestrationStore::open(&path, "generation-a").unwrap();
    assert!(
        reserve(
            &mut restored,
            &d.scope,
            &cap,
            "restored",
            account(&d),
            &"a".repeat(64),
            4
        )
        .is_err()
    );
    assert_eq!(
        restored.query_budget_status(&cap).unwrap().reserved_nano,
        "0"
    );
    assert!(
        restored
            .set_budget_policy(&d.scope, 400, None, now_ms())
            .is_err()
    );
    let mut s = d.owner.store_guard().unwrap();
    reserve(
        &mut s,
        &d.scope,
        &cap,
        "original",
        account(&d),
        &"a".repeat(64),
        4,
    )
    .unwrap();
}

#[test]
fn r726_missing_local_policy_or_audit_and_a_different_provisioner_fail_closed() {
    for reason in ["authority", "receipt", "audit", "identity", "amount"] {
        let (d, cap, preview) = ready(1);
        activate(&d, &preview);
        match reason{
            "authority"=>d.f.pin(true),
            "receipt"=>mutation(&d,"DELETE FROM settings WHERE key GLOB 'budget.direct.limit.v1.*'"),
            "audit"=>mutation(&d,"INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='budget.restricted.renewal.v1'"),
            "identity"=>mutation(&d,"DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*'"),
            _=>mutation(&d,"UPDATE budget_reservations SET limit_nano='80' WHERE state='policy' AND scope_key GLOB 'acct:*'"),
        }
        let mut s = d.owner.store_guard().unwrap();
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &cap,
                "denied",
                account(&d),
                &"a".repeat(64),
                4
            )
            .is_err(),
            "{reason}"
        );
        assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
    }
}
