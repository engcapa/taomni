//! Reproduce the original 257th-invoice boundary with a genuine signed
//! subscription report and distinct final statements in a disposable store.
use super::*;

struct Dataset {
    f: Fixture,
    owner: OrchestrationService,
    report: Value,
    recorded: Value,
    dispatch: String,
    _dir: tempfile::TempDir,
}

impl Dataset {
    fn signed(n: usize) -> Self {
        let f = Fixture::new();
        let (dir, owner, dispatch) = setup(&f, false);
        let report = report(&f, &dispatch);
        let checked = review(&owner, &f, &report).unwrap();
        let recorded = apply(&owner, &f, &report, &checked).unwrap();
        owner
            .commit(|s| {
                s.set_budget_policy(SCOPE, 50000, Some(200), 101)?;
                for index in 1..=n {
                    let mut b = f.invoice(&dispatch);
                    if index > 1 {
                        let turn = format!("turn-{index:05}");
                        let native = format!("native-{index}");
                        let receipt = format!("receipt-{index}");
                        s.reserve_budget_turn(SCOPE, &dispatch, &turn, Some(20), true, 104)?;
                        s.record_reservation_request_link(
                            &dispatch,
                            &turn,
                            Some(&turn),
                            Some(&native),
                            Some(&receipt),
                            104,
                        )?;
                        b["reservationTurnId"] = json!(turn);
                        b["nativeTurn"] = json!(native);
                        b["receiptId"] = json!(receipt);
                    }
                    if index % 2 == 0 {
                        b["issuedAtMs"] = json!(106);
                    }
                    b["totalNano"] = json!("10");
                    b["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
                    s.stage_statement(&f.sign(trust::INVOICE_DOMAIN, &b), 110)?;
                }
                // setup has already fenced the original turn. The added
                // reservations must go through the stop transition too.
                // Late exit reconciliation does not settle live reservations.
                assert_eq!(
                    s.query_budget_status(SCOPE)?.reserved_nano,
                    (n.saturating_sub(1) * 20).to_string()
                );
                s.settle_dispatch_budgets(&dispatch, "unknown", 110)?;
                assert_eq!(s.query_budget_status(SCOPE)?.reserved_nano, "0");
                s.reconcile_dispatch_budgets_from_ledger(&dispatch, 111)?;
                assert_eq!(s.query_budget_status(SCOPE)?.settled_nano, "0");
                Ok(())
            })
            .unwrap();
        Self {
            f,
            owner,
            report,
            recorded,
            dispatch,
            _dir: dir,
        }
    }

    fn call(&self, op: Value) -> Result<Value, OrchestrationError> {
        call(&self.owner, json!({"type":"comparisonScan","operation":op}))
    }

    fn target(&self) -> Value {
        let value = &self.recorded["summary"]["balance"];
        json!({"type":"begin","cycleRef":value["cycleRef"],"revision":value["revision"]})
    }

    fn start(&self) -> Value {
        self.call(self.target()).unwrap()
    }

    fn step(&self, progress: &Value) -> Result<Value, OrchestrationError> {
        self.call(
            json!({"type":"advance","ticket":progress["ticket"],"checked":progress["checked"]}),
        )
    }

    fn finish(&self, mut state: Value) -> Value {
        let ticket = state["ticket"].clone();
        let turns = state["turns"].as_u64().unwrap();
        for _ in 0..64 {
            if state["status"] == "compared" {
                return state;
            }
            assert_eq!(state["status"], "scanning");
            for hidden in [
                "balance",
                "detail",
                "coveredNano",
                "held",
                "newer",
                "remainingNano",
            ] {
                assert!(state.get(hidden).is_none());
            }
            let expected = (state["checked"].as_u64().unwrap() + 16).min(turns);
            state = self.step(&state).unwrap();
            assert_eq!(state["ticket"], ticket);
            assert_eq!(state["turns"], turns);
            assert_eq!(state["checked"], expected);
        }
        assert_eq!(state["status"], "compared");
        state
    }

    fn snapshot(&self) -> Value {
        let s = self.owner.store_guard().unwrap();
        serde_json::to_value(s.query_budget_status(SCOPE).unwrap()).unwrap()
    }
}

#[test]
fn r341_all_257_signed_credits_keep_the_legacy_limit_and_return_the_verified_balance() {
    let d = Dataset::signed(257);
    let prior = d.snapshot();
    let legacy = compare(&d.owner, &d.recorded).unwrap();
    assert_eq!(legacy["detail"], json!({"status":"tooMany"}));
    let first = d.start();
    assert_eq!(first["checked"], 0);
    assert_eq!(first["turns"], 257);
    let finished = d.finish(first);
    assert_eq!(finished["checked"], 257);
    assert_eq!(finished["balance"], legacy["balance"]);
    assert_eq!(finished["balance"]["remainingNano"], "94");
    assert_eq!(
        finished["detail"],
        json!({
            "status":"verified","turns":257,"coveredNano":"1799","held":257,
            "newer":129,"aboveReported":true,
        })
    );
    for hidden in [
        "verified-a",
        "proof-7",
        "test-issuer",
        "signatureHex",
        "native-",
        "receipt-",
    ] {
        assert!(!finished.to_string().contains(hidden));
    }
    assert!(d.step(&finished).is_err());
    assert_eq!(prior, d.snapshot());
    assert_eq!(count(&d.owner), 1);
}

#[test]
fn r341_compare_cancel_replacement_epoch_and_issuer_revocation_do_not_restore_progress() {
    let d = Dataset::signed(18);
    let first = d.start();
    let next = d.step(&first).unwrap();
    assert_eq!(next["checked"], 16);
    assert!(d.step(&first).is_err());
    let cancelled = d
        .call(json!({"type":"cancel","ticket":next["ticket"]}))
        .unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert!(d.step(&next).is_err());
    let older = d.start();
    let latest = d.start();
    assert!(d.step(&older).is_err());
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(d.step(&latest).is_err());
    let before_revoke = d.start();
    d.f.pin(true);
    assert!(d.step(&before_revoke).is_err());
    assert!(d.call(d.target()).is_err());
    d.f.pin(false);
    let recovered = d.finish(d.start());
    assert_eq!(recovered["detail"]["turns"], 18);
}

#[test]
fn r341_comparison_and_renewal_tickets_are_independent_and_unrelated_writes_can_be_rechecked() {
    let d = Dataset::signed(17);
    let first = d.start();
    let progress = d.step(&first).unwrap();
    let (run, scope, review) = d
        .owner
        .commit(|s| {
            let run = s
                .create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "other-project".into(),
                        base_ref: "main".into(),
                        objective: "separate".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    101,
                )?
                .0;
            let scope = format!("run:{run}");
            s.set_budget_policy(&scope, 100, Some(200), 102)?;
            let before = crate::orchestration::run_budget::status(s, &scope)?;
            Ok((run, scope, before["renewalReview"].clone()))
        })
        .unwrap();
    let other = call(
        &d.owner,
        json!({"type":"periodScan","operation":{"type":"begin",
        "scopeKey":scope,"renewalReview":review,"target":{"runId":run}}}),
    )
    .unwrap();
    assert_eq!(other["status"], "standard");
    assert!(
        call(
            &d.owner,
            json!({"type":"periodScan","operation":{
        "type":"cancel","ticket":progress["ticket"]}})
        )
        .is_err()
    );
    let result = d.finish(progress);
    assert_eq!(result["detail"]["turns"], 17);
    assert_eq!(result["detail"]["coveredNano"], "119");
}

#[test]
fn r341_same_net_corrections_and_replaced_reports_invalidate_the_prior_comparison() {
    let d = Dataset::signed(17);
    let midway = d.step(&d.start()).unwrap();
    invoice(&d.owner, &d.f, &d.dispatch, 2, 7);
    assert!(d.step(&midway).is_err());
    let another = d.step(&d.start()).unwrap();
    let mut updated = d.report.clone();
    updated["revision"] = json!(2);
    updated["usedNano"] = json!("20");
    updated["remainingNano"] = json!("80");
    let next = review(&d.owner, &d.f, &updated).unwrap();
    apply(&d.owner, &d.f, &updated, &next).unwrap();
    assert!(d.step(&another).is_err());
    assert!(d.call(d.target()).is_err());
    let mut current = d.target();
    current["revision"] = json!("2");
    let final_summary = d.finish(d.call(current).unwrap());
    assert_eq!(final_summary["balance"]["remainingNano"], "80");
    assert_eq!(final_summary["detail"]["turns"], 17);
}

#[test]
fn r341_no_partial_credits_after_a_late_exit_or_a_missing_last_receipt() {
    let d = Dataset::signed(17);
    let checking = d.step(&d.start()).unwrap();
    d.owner
        .store_guard()
        .unwrap()
        .record_fenced_exit(&d.dispatch, &exit(true), 120)
        .unwrap();
    assert!(d.step(&checking).is_err());
    let current = d.finish(d.start());
    assert_eq!(current["detail"]["held"], 0);
    let status = d
        .owner
        .store_guard()
        .unwrap()
        .query_budget_status(SCOPE)
        .unwrap();
    assert_eq!(status.settled_nano, "170");
    assert_eq!(status.unknown_nano, "0");
    let checking = d.step(&d.start()).unwrap();
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "DELETE FROM fenced_turn_final_costs WHERE receipt_id='receipt-a'",
            [],
        )
        .unwrap();
    assert!(d.step(&checking).is_err());
    assert!(d.step(&checking).is_err());
    assert_eq!(
        compare(&d.owner, &d.recorded).unwrap()["detail"]["status"],
        "unverified"
    );
}

#[test]
fn r341_duplicate_targets_overflow_and_unauthorized_windows_cannot_release_a_sum() {
    let d = Dataset::signed(0);
    let empty = d.start();
    assert_eq!(empty["status"], "compared");
    assert_eq!(empty["detail"]["turns"], 0);
    assert_eq!(empty["detail"]["coveredNano"], "0");
    let op = json!({"type":"comparisonScan","operation":d.target()});
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    assert!(execute(&d.owner, "detached", epoch, request(op.clone())).is_err());
    let mut forged = op;
    forged["operation"]["account"] = json!("verified-a");
    assert!(
        serde_json::from_value::<Request>(json!({"generation":"generation-a","action":forged}))
            .is_err()
    );

    // Exercise the row bound before signature verification. These candidate
    // rows deliberately do not supply distinct native turn evidence.
    let mut bill = d.f.invoice(&d.dispatch);
    bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
    bill["totalNano"] = json!("10");
    let raw = d.f.sign(trust::INVOICE_DOMAIN, &bill);
    let seed = |first: i64, last: i64| {
        d.owner.store_guard().unwrap().conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT ?3 UNION ALL SELECT i+1 FROM n WHERE i<?4)
             INSERT INTO billing_turn_statements(dispatch_id,reservation_turn_id,revision,envelope,received_at_ms)
             SELECT ?1,'missing-'||i,1,?2,110 FROM n",params![d.dispatch,raw,first,last]
        ).unwrap();
    };
    seed(1, 1024);
    let exact = d.start();
    assert_eq!(exact["turns"], 1024);
    assert!(d.step(&exact).is_err());
    seed(1025, 1025);
    let limit = d.start();
    assert_eq!(limit["status"], "limit");
    assert_eq!(limit["limit"], 1024);
    assert_eq!(limit["turns"], 1025);
    assert!(limit.get("detail").is_none() && limit.get("ticket").is_none());
}
