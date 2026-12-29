use super::*;

#[path = "subscription_scope_tests.rs"]
mod scope_tests;
use crate::orchestration::{budget_store::build_budget_scope_key, contract::OrchestrationResponse};

struct Data {
    f: Fixture,
    owner: OrchestrationService,
    run: String,
    scope: String,
    previous: Value,
    next: Value,
    _folder: tempfile::TempDir,
}

impl Data {
    fn new() -> Self {
        Self::seed(true)
    }

    fn seed(include_charge: bool) -> Self {
        let f = Fixture::new();
        let scope = build_budget_scope_key("verified-a", "claude-code", "local", "*", Some(200));
        let (folder, owner, dispatch) =
            setup_with_policy(&f, true, include_charge.then_some(scope.as_str()));
        let previous = report(&f, &dispatch);
        let mut next = previous.clone();
        next["cycleStartMs"] = json!(200);
        next["cycleEndMs"] = json!(now_ms() + 600_000);
        next["observedAtMs"] = json!(230);
        next["issuedAtMs"] = json!(231);
        next["reportId"] = json!("next");
        let run = owner
            .commit(|s| {
                let (run, _) = s.create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "plan".into(),
                        base_ref: "main".into(),
                        objective: "review".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    110,
                )?;
                if !include_charge {
                    s.set_budget_policy(&scope, 100, None, 110)?;
                }
                Ok(run)
            })
            .unwrap();
        if include_charge {
            assert_eq!(
                owner
                    .store_guard()
                    .unwrap()
                    .query_budget_status(&scope)
                    .unwrap()
                    .unknown_nano,
                "20"
            );
            invoice(&owner, &f, &dispatch, 1, 7);
            let status = owner
                .store_guard()
                .unwrap()
                .query_budget_status(&scope)
                .unwrap();
            assert_eq!(status.settled_nano, "10");
            assert_eq!(status.unknown_nano, "0");
        }
        Self {
            f,
            owner,
            run,
            scope,
            previous,
            next,
            _folder: folder,
        }
    }
    fn install(&self, bill: &Value) {
        let proposal = review(&self.owner, &self.f, bill).unwrap();
        apply(&self.owner, &self.f, bill, &proposal).unwrap();
    }
    fn pair(&self) {
        self.install(&self.previous);
        self.install(&self.next);
    }
    fn offer(&self) -> Value {
        let before = self
            .send("main", "budget.status", json!({"scopeKey":self.scope}))
            .result
            .unwrap();
        call(
            &self.owner,
            json!({"type":"boundary","scopeKey":self.scope,"runId":self.run,
            "renewalReview":before["renewalReview"]}),
        )
        .unwrap()
    }
    fn params(&self) -> Value {
        let offer = self.offer();
        let candidate = &offer["boundary"];
        assert_eq!(candidate["previousRevision"], "1");
        assert_eq!(candidate["startMs"], 200);
        assert_eq!(candidate["planId"], "monthly");
        assert!(candidate.get("remainingNano").is_none() && candidate.get("identity").is_none());
        json!({"scopeKey":self.scope,"limitNano":"49","inheritComposite":true,
            "renewalReview":offer["renewalReview"],"renewExpectedResetAtMs":200,"resetAtMs":candidate["endMs"],
            "subscriptionBoundary":{"runId":self.run,"confirmed":true,"review":candidate["review"]}})
    }
    fn send(&self, label: &str, cmd: &str, p: Value) -> OrchestrationResponse {
        self.owner.execute(
            &AuthenticatedPrincipal::desktop_human(label, now_ms()),
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: uuid::Uuid::new_v4().to_string(),
                command: cmd.to_owned(),
                params: p,
            },
        )
    }
    fn original(&self) {
        let c = self.owner.store_guard().unwrap();
        assert_eq!(
            c.query_budget_status(&self.scope).unwrap().reset_at_ms,
            Some(200)
        );
        let count: i64 = c
            .conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE policy='billing.subscription.boundary.v1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[test]
fn r231_signed_boundary_requires_both_consecutive_reports_and_preserves_manual_limit() {
    let d = Data::new();
    assert!(d.offer()["boundary"].is_null());
    d.install(&d.next);
    assert!(d.offer()["boundary"].is_null());
    d.install(&d.previous);
    let request = d.params();
    let result = d.send("main", "budget.set", request.clone());
    assert!(result.ok, "{result:?}");
    let receipt = result.result.unwrap();
    assert_eq!(
        receipt["subscriptionBoundaryReview"],
        request["subscriptionBoundary"]["review"]
    );
    assert_eq!(receipt["limitNano"], "49");
    assert_eq!(receipt["resetAtMs"], d.next["cycleEndMs"]);
    assert_eq!(receipt["closedPeriods"][0]["previousResetAtMs"], 200);
    assert!(!d.send("main", "budget.set", request).ok);
    let log: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='billing.subscription.boundary.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!log.contains("verified-a") && !log.contains("proof-7"));
    let stored: Value = serde_json::from_str(&log).unwrap();
    assert_eq!(stored["untilMs"], receipt["resetAtMs"]);
    assert_eq!(stored["review"], receipt["subscriptionBoundaryReview"]);
}

#[test]
fn r231_equal_balance_correction_vault_or_restart_invalidates_boundary_consent() {
    let mut d = Data::new();
    d.pair();
    let p = d.params();
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(!d.send("main", "budget.set", p).ok);
    let p = d.params();
    let profile = d.owner.data_dir().unwrap().to_owned();
    drop(d.owner);
    d.owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert!(!d.send("main", "budget.set", p).ok);
    let p = d.params();
    let mut corrected = d.next.clone();
    corrected["revision"] = json!(2);
    d.install(&corrected);
    assert!(!d.send("main", "budget.set", p).ok);
    let p = d.params();
    let mut prior = d.previous.clone();
    prior["revision"] = json!(2);
    d.install(&prior);
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
}

#[test]
fn r231_ambiguous_plan_or_unbound_turn_cannot_offer_an_account_period() {
    let d = Data::new();
    d.pair();
    assert!(d.offer()["boundary"].is_object());
    for original in [&d.previous, &d.next] {
        let mut other = original.clone();
        other["planId"] = json!("annual");
        d.install(&other);
    }
    assert!(d.offer()["boundary"].is_null());
    d.original();
    drop(d);
    let d = Data::new();
    d.pair();
    d.owner
        .store_guard()
        .unwrap()
        .reserve_budget_turn(&d.scope, "unattributed", "turn-1", Some(10), true, 115)
        .unwrap();
    assert!(d.offer()["boundary"].is_null());
    d.original();
}

#[test]
fn r231_no_downgrade_to_a_manual_edit_wrong_dates_other_windows_or_mismatched_receipts() {
    let d = Data::new();
    d.pair();
    let p = d.params();
    for (field, value) in [
        ("resetAtMs", json!(now_ms() + 800_000)),
        ("renewExpectedResetAtMs", json!(100)),
        ("scopeKey", json!("run:other")),
        ("inheritComposite", json!(false)),
        ("renewalReview", json!("c".repeat(64))),
    ] {
        let mut altered = p.clone();
        altered[field] = value;
        assert!(!d.send("main", "budget.set", altered).ok, "{field}");
    }
    for (field, value) in [
        ("review", json!("d".repeat(64))),
        ("confirmed", json!(false)),
        ("runId", json!("other")),
        ("extra", json!(true)),
    ] {
        let mut altered = p.clone();
        altered["subscriptionBoundary"][field] = value;
        assert!(!d.send("main", "budget.set", altered).ok, "{field}");
    }
    assert!(!d.send("detached", "budget.set", p.clone()).ok);
    assert!(
        !d.send(
            "main",
            "budget.set",
            json!({"scopeKey":"run:new","limitNano":"100",
        "subscriptionBoundary":p["subscriptionBoundary"]})
        )
        .ok
    );
    d.f.pin(true);
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
}

#[test]
fn r231_signed_alignment_rolls_back_on_audit_failure_and_never_blocks_ordinary_renewal() {
    let d = Data::new();
    d.pair();
    let mut p = d.params();
    d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER fail_alignment BEFORE INSERT ON audit_log WHEN NEW.policy='billing.subscription.boundary.v1'
         BEGIN SELECT RAISE(ABORT,'denied'); END;").unwrap();
    assert!(!d.send("main", "budget.set", p.clone()).ok);
    d.original();
    p.as_object_mut().unwrap().remove("subscriptionBoundary");
    p["resetAtMs"] = json!(now_ms() + 123_456);
    let result = d.send("main", "budget.set", p);
    assert!(result.ok, "{result:?}");
    assert!(
        result
            .result
            .unwrap()
            .get("subscriptionBoundaryReview")
            .is_none()
    );
}

#[test]
fn r231_rejects_a_nonowner_run_and_explicitly_unsupported_dimensions() {
    let d = Data::new();
    d.pair();
    let offer = d.offer();
    for scope in [
        "run:any",
        "account:verified-a",
        "acct:*|src:codex|env:local|run:*|reset:200",
        "acct:verified-a|src:*|env:local|run:*|reset:200",
        "acct:verified-a|src:codex|env:*|run:*|reset:200",
    ] {
        let request = json!({"type":"boundary","runId":d.run,"scopeKey":scope,"renewalReview":offer["renewalReview"]});
        assert!(call(&d.owner, request).is_err());
    }
    let p = d.params();
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE runs SET coordinator_principal='other' WHERE id=?1",
            [&d.run],
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
}

#[test]
fn r231_signed_dates_do_not_bypass_recovery_for_a_late_policy_without_actor_coverage() {
    let data = Data::seed(false);
    data.pair();
    let mut params = data.params();
    for signed in [true, false] {
        if !signed {
            params
                .as_object_mut()
                .unwrap()
                .remove("subscriptionBoundary");
        }
        let result = data.send("main", "budget.set", params.clone());
        assert!(!result.ok);
        assert_eq!(
            result.error.unwrap().message_key,
            "orch.error.budgetActorRecoveryRequired"
        );
        data.original();
    }
}
