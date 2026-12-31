//! Use signed historical windows and a production-issued, unused ceiling.
//! No time travel, account access, provider or billing service.
use super::*;
use crate::orchestration::billing_receipts::entitlement::issue_test_limit;

fn former(d: &Data) -> String {
    build_budget_scope_key("verified-a", "claude-code", "local", &d.run, Some(300))
}

fn expired(gap: bool, extra: bool) -> (Data, String) {
    let (d, id) = funded_with_period(false, true, None, false, false, Some(400));
    attest(&d, &id, &d.f.identity());
    let mut second = staggered(&d, "codex", "other", "verified-b");
    second.prior = covered(second.prior, 7);
    second.settle(&d).unwrap();
    update(&d, 7);
    d.install(&second.prior);

    // At 260 the original report [200,400) covered this untouched policy.
    let original = participant(&d);
    assert_eq!(original["endMs"], 400);
    let identity: Identity = serde_json::from_value(d.f.identity()).unwrap();
    let original_id = d
        .owner
        .commit(|s| issue_test_limit(s, &d.run, identity, &original, 300, 260, "250"))
        .unwrap();
    assert_eq!(counts(&d), (1, 1, 1));
    let mut next = d.next.clone();
    next["reportId"] = json!("after-initial-ceiling");
    next["cycleStartMs"] = json!(if gap { 401 } else { 400 });
    next["cycleEndMs"] = json!(if extra { 600 } else { now_ms() + 600000 });
    next["observedAtMs"] = json!(420);
    next["issuedAtMs"] = json!(421);
    d.install(&next);
    if extra {
        next["reportId"] = json!("third-signed-period");
        next["cycleStartMs"] = json!(600);
        next["cycleEndMs"] = json!(now_ms() + 600000);
        next["observedAtMs"] = json!(620);
        next["issuedAtMs"] = json!(621);
        d.install(&next);
    }
    (d, original_id)
}

fn proposal(d: &Data) -> Value {
    let mut op = start(d, false);
    op["change"]["type"] = json!("replace");
    op
}

fn review_prior(d: &Data) -> Value {
    let comparison = compare(d);
    let account = row(&comparison, "claude-code");
    assert_eq!(account["state"], "expiredUnused");
    assert_eq!(account["gap"], false);
    let preview = preview_limit(d, proposal(d)).unwrap();
    let old = &preview["previous"];
    assert_eq!(old["limitNano"], "250");
    assert_eq!(old["resetAtMs"], 300);
    assert_eq!(old["issuedAtMs"], 260);
    assert_eq!(old["startMs"], 200);
    assert_eq!(old["endMs"], 400);
    assert_eq!(old.as_object().unwrap().len(), 6);
    assert_eq!(preview["limitNano"], "45");
    assert_eq!(preview["action"], "replace");
    assert_eq!(preview["status"], "review");
    preview
}

fn confirm(view: &Value) -> Value {
    let mut result = accept_limit(view);
    result["previous"] = view["previous"].clone();
    result
}

#[test]
fn r716_replace_only_the_verified_unused_limit_across_contiguous_issuer_windows() {
    for extra in [false, true] {
        let (d, original) = expired(false, extra);
        let before = status(&d);
        let preview = review_prior(&d);
        for secret in [
            original.as_str(),
            "verified-a",
            "verified-b",
            "after-initial-ceiling",
            "acct:",
            "signatureHex",
        ] {
            assert!(!preview.to_string().contains(secret));
        }
        let op = confirm(&preview);
        let result = issue(&d, op.clone()).unwrap();
        assert_eq!(result["action"], "replace");
        assert_eq!(result["status"], "applied");
        assert_eq!(result["previous"], preview["previous"]);
        assert_eq!(result["resetAtMs"], preview["resetAtMs"]);
        assert_ne!(result["operationId"], preview["ticket"]);
        assert_ne!(result["operationId"], original);
        assert!(issue(&d, op).is_err());
        assert_eq!(counts(&d), (1, 1, 3));
        assert_eq!(status(&d), before);
        let next = exact(&d, &result);
        {
            let s = d.owner.store_guard().unwrap();
            let state = s.query_budget_status(&next).unwrap();
            assert_eq!(state.limit_nano, "45");
            assert_eq!(state.total_committed_nano, "0");
            assert_eq!(state.reset_at_ms, result["resetAtMs"].as_i64());
            let gone: bool = s
                .conn
                .query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM budget_reservations WHERE scope_key=?1)
                AND NOT EXISTS(SELECT 1 FROM settings WHERE key=?2)",
                    params![former(&d), personal_limit(&former(&d))],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(gone);
            let audit:String=s.conn.query_row("SELECT result FROM audit_log WHERE operation_id=?1 AND policy='budget.direct.replace.v1' AND decision='replace'",
                [result["operationId"].as_str().unwrap()],|r|r.get(0)).unwrap();
            let receipt: Value = serde_json::from_str(&audit).unwrap();
            assert_eq!(receipt.as_object().unwrap().len(), 2);
            assert_ne!(receipt["issuance"], receipt["withdrawal"]);
            assert!(!audit.contains("verified") && !audit.contains("acct:"));
        }
        assert_eq!(row(&compare(&d), "claude-code")["state"], "running");
        let undo = preview_limit(&d, start(&d, true)).unwrap();
        assert!(undo.get("previous").is_none());
        issue(&d, accept_limit(&undo)).unwrap();
        assert_eq!(counts(&d), (0, 0, 4));
        assert_eq!(status(&d), before);
    }
}

#[test]
fn r716_explicit_retirement_can_remove_only_the_old_amount_without_setting_another_one() {
    let (d, _) = expired(false, false);
    let before = status(&d);
    let view = preview_limit(&d, start(&d, true)).unwrap();
    assert_eq!(view["action"], "withdraw");
    assert_eq!(view["previous"]["limitNano"], view["limitNano"]);
    assert_eq!(view["resetAtMs"], 300);
    let reply = issue(&d, confirm(&view)).unwrap();
    assert_eq!(reply["previous"], view["previous"]);
    assert_eq!(counts(&d), (0, 0, 2));
    assert_eq!(status(&d), before);
}

#[test]
fn r716_expired_limits_never_recycle_an_earlier_account_approval_or_a_different_date() {
    let (d, _) = expired(false, false);
    let old = review_prior(&d);
    let fresh = review_prior(&d);
    assert!(issue(&d, confirm(&old)).is_err());
    assert_eq!(counts(&d), (1, 1, 1));
    // Malformed envelopes fail at IPC decoding, before the typed operation.
    // The ordinary execution helper requires a successfully decoded request.
    let decode = |operation: Value| {
        serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
            json!({"generation":"generation-a","action":{"type":"independentLimit","operation":operation}}),
        )
    };
    assert!(decode(confirm(&fresh)).is_ok());
    let mut extended = fresh["previous"].clone();
    extended["unknown"] = json!(false);
    for malformed in [Value::Null, extended, json!({}), json!([])] {
        let mut answer = confirm(&fresh);
        answer["previous"] = malformed;
        assert!(decode(answer).is_err());
        assert_eq!(counts(&d), (1, 1, 1));
    }
    for (field, value) in [
        ("issuedAtMs", json!(261)),
        ("startMs", json!(100)),
        ("endMs", json!(401)),
        ("revision", json!("20")),
        ("limitNano", json!("45")),
        ("resetAtMs", json!(301)),
    ] {
        let mut answer = confirm(&review_prior(&d));
        answer["previous"][field] = value;
        assert!(decode(answer.clone()).is_ok(), "{field}");
        assert!(issue(&d, answer).is_err(), "{field}");
        assert_eq!(counts(&d), (1, 1, 1));
    }
    let omitted = review_prior(&d);
    assert!(issue(&d, accept_limit(&omitted)).is_err());
    for field in ["confirmed", "preserveRun"] {
        let mut no = confirm(&review_prior(&d));
        no[field] = json!(false);
        assert!(issue(&d, no).is_err());
    }
}

#[test]
fn r716_neither_gaps_future_overlap_nor_an_active_prior_ceiling_can_be_treated_as_expiry() {
    let (d, _) = expired(true, false);
    assert_eq!(row(&compare(&d), "claude-code")["state"], "gap");
    assert!(preview_limit(&d, proposal(&d)).is_err());
    assert!(preview_limit(&d, start(&d, true)).is_err());
    assert_eq!(counts(&d), (1, 1, 1));
    drop(d);
    let (d, _) = disjoint(1);
    assert!(preview_limit(&d, proposal(&d)).is_err());
    apply_new(&d);
    assert!(preview_limit(&d, proposal(&d)).is_err());
    assert_eq!(counts(&d), (1, 1, 1));
    drop(d);
    let (d, _) = expired(false, false);
    let start = proposal(&d);
    for reset in [
        300,
        now_ms() - 1,
        start["participant"]["endMs"].as_i64().unwrap() + 1,
    ] {
        let mut request = start.clone();
        request["change"]["resetAtMs"] = json!(reset);
        assert!(issue(&d, request).is_err());
        assert_eq!(counts(&d), (1, 1, 1));
    }
}

#[test]
fn r716_ledger_changes_relock_and_ambiguous_account_history_stop_the_replacement() {
    for why in ["edit", "audit", "warning", "authority", "exit", "cancel"] {
        let (d, _) = expired(false, false);
        let old = review_prior(&d);
        match why {
            "edit" => mutation(
                &d,
                "UPDATE budget_reservations SET limit_nano='251' WHERE scope_key GLOB 'acct:*'",
            ),
            "audit" => mutation(
                &d,
                "UPDATE audit_log SET result='{}' WHERE policy='budget.direct.limit.v1'",
            ),
            "warning" => mutation(
                &d,
                "UPDATE budget_reservations SET warned_80=1 WHERE scope_key GLOB 'acct:*'",
            ),
            "authority" => {
                d.owner.on_vault_locked(now_ms()).unwrap();
            }
            "exit" => mutation(&d, "UPDATE fenced_dispatch_exits SET confirmed_at_ms=290"),
            _ => {
                issue(&d, json!({"type":"cancel","ticket":old["ticket"]})).unwrap();
            }
        }
        assert!(issue(&d, confirm(&old)).is_err(), "{why}");
        assert_eq!(counts(&d), (1, 1, 1));
    }
}

#[test]
fn r716_rollback_retains_the_old_limit_if_successor_audit_or_final_event_is_rejected() {
    for guard in [
        "BEFORE INSERT ON budget_reservations WHEN NEW.scope_key GLOB 'acct:*'",
        "BEFORE INSERT ON audit_log WHEN NEW.policy='budget.direct.limit.v1' AND NEW.decision='set'",
        "BEFORE INSERT ON audit_log WHEN NEW.policy='budget.direct.replace.v1'",
        "BEFORE INSERT ON events WHEN NEW.event_type='budget.independent_limit' AND json_extract(NEW.projection_json,'$.action')='replace'",
    ] {
        let (d, _) = expired(false, false);
        let old = review_prior(&d);
        mutation(
            &d,
            &format!("CREATE TRIGGER refuse_next {guard} BEGIN SELECT RAISE(ABORT,'blocked');END;"),
        );
        assert!(issue(&d, confirm(&old)).is_err());
        assert_eq!(counts(&d), (1, 1, 1));
        assert_eq!(
            d.owner
                .store_guard()
                .unwrap()
                .query_budget_status(&former(&d))
                .unwrap()
                .limit_nano,
            "250"
        );
        mutation(&d, "DROP TRIGGER refuse_next");
        assert_eq!(row(&compare(&d), "claude-code")["state"], "expiredUnused");
    }
}
