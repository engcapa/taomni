use super::*;

pub(super) struct Another {
    pub(super) bill: Value,
    pub(super) prior: Value,
    pub(super) next: Value,
}

impl Another {
    fn new(d: &Data, account: &str, issuer: &str) -> Self {
        Self::for_provider(d, account, issuer, "claude-code")
    }

    pub(super) fn for_provider(d: &Data, account: &str, issuer: &str, provider: &str) -> Self {
        let mut identity = d.f.identity();
        identity["provider"] = json!(provider);
        identity["issuer"] = json!(issuer);
        identity["account"] = json!(account);
        identity["instance"] = json!(format!("instance-{account}"));
        identity["proofId"] = json!(format!("proof-{account}"));
        let session = format!("session-{account}");
        let native = format!("native-{account}");
        let dispatch = d
            .owner
            .commit(|s| {
                let run = if let Some(schedule) = d.scope.strip_prefix("trigger:") {
                    let actual = s
                        .create_run(
                            "desktop-human",
                            &CreateRunParams {
                                project_id: "project".into(),
                                base_ref: "main".into(),
                                objective: "second occurrence".into(),
                                lead_agent: "Claude Code".into(),
                                policy_ref: None,
                            },
                            101,
                        )?
                        .0;
                    let raw: String = s
                        .conn
                        .query_row(
                            "SELECT config_json FROM automation_triggers WHERE id=?1",
                            [schedule],
                            |r| r.get(0),
                        )
                        .unwrap();
                    automation_budget::record_binding(
                        s,
                        &actual,
                        schedule,
                        &serde_json::from_str(&raw).unwrap(),
                    )?;
                    actual
                } else {
                    d.run.clone()
                };
                let (agent, mode) = if provider == "codex" {
                    ("Codex", "reserve")
                } else {
                    ("Claude Code", "strict")
                };
                let spec = json!({"estimatedTurnNano":"20","turnMode":mode,"accountScope":account});
                s.create_task(
                    &CreateTaskParams {
                        run_id: run,
                        title: "next account".into(),
                        agent_id: agent.into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec,
                        requested_scope: vec!["worktree:read".into()],
                        branch: None,
                    },
                    102,
                )?;
                let claim = s.claim_next(103)?.unwrap();
                let id = claim.dispatch_id;
                s.mark_dispatch_active(&id, 104)?;
                let binding: Identity = serde_json::from_value(identity.clone()).unwrap();
                s.bind_billing_identity(&id, provider, &session, Some(&binding), 104)?;
                s.conn
                    .execute(
                        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
                           native_session_ref,workspace_identity,updated_at)
                         VALUES('sess-'||?1,?1,?4,'fixture',?2,?3,'worktree',104)",
                        params![id, account, session, provider],
                    )
                    .unwrap();
                s.record_reservation_request_link(
                    &id,
                    "turn-1",
                    Some("turn-1"),
                    Some(&native),
                    Some(&format!("request-{account}")),
                    104,
                )?;
                s.fence_stopped_actor(&id, Some(claim.epoch), &exit(false), 105)?;
                s.fence_stopped_actor(&id, Some(claim.epoch), &exit(true), 106)?;
                Ok(id)
            })
            .unwrap();
        let mut bill = d.f.invoice(&dispatch);
        bill["identity"] = identity.clone();
        bill["nativeSession"] = json!(session);
        bill["nativeTurn"] = json!(native);
        bill["receiptId"] = json!(format!("receipt-{account}"));
        bill["subscription"] = json!({"planId":"studio","coveredNano":"7"});
        bill["totalNano"] = json!("10");
        let report = |mut b: Value, id: &str| {
            b["dispatchId"] = json!(dispatch);
            b["identity"] = identity.clone();
            b["planId"] = json!("studio");
            b["reportId"] = json!(format!("{id}-{account}"));
            b
        };
        Self {
            bill,
            prior: report(d.previous.clone(), "prior"),
            next: report(d.next.clone(), "next"),
        }
    }

    pub(super) fn settle(&self, d: &Data) -> Result<(), OrchestrationError> {
        d.owner.store_guard()?.import_statement(
            &AuthenticatedPrincipal::desktop_human("main", 110),
            &json!({"statement":d.f.sign(trust::INVOICE_DOMAIN,&self.bill)}),
            false,
            110,
        )?;
        Ok(())
    }

    pub(super) fn pair(&self, d: &Data) {
        d.install(&self.prior);
        d.install(&self.next);
    }

    fn install(d: &Data, account: &str) -> Self {
        let extra = Self::new(d, account, "test");
        extra.settle(d).unwrap();
        extra.pair(d);
        extra
    }
}

pub(super) fn lookup(d: &Data) -> Result<Value, OrchestrationError> {
    let before = d
        .send("main", "budget.status", json!({"scopeKey":d.scope}))
        .result
        .unwrap();
    call(
        &d.owner,
        json!({"type":"boundary","scopeKey":d.scope,"runId":d.run,
        "renewalReview":before["renewalReview"],"includeAccounts":true}),
    )
}

fn shared(d: &Data) -> Value {
    let offer = lookup(d).unwrap();
    let candidate = &offer["boundary"];
    assert_eq!(candidate["startMs"], 200, "{offer}");
    assert!(candidate.get("accountAlias").is_none() && candidate.get("planId").is_none());
    assert!(candidate["accounts"].is_array());
    json!({"scopeKey":d.scope,"limitNano":"49","renewExpectedResetAtMs":200,
        "resetAtMs":candidate["endMs"],"renewalReview":offer["renewalReview"],
        "subscriptionBoundary":{"runId":d.run,"confirmed":true,"review":candidate["review"],
        "accounts":candidate["accounts"]}})
}

#[test]
fn r301_shared_period_closes_only_one_owned_run_or_schedule_and_audits_every_account() {
    for trigger in [false, true] {
        let (d, _) = direct(trigger, true);
        assert_eq!(lookup(&d).unwrap(), d.offer());
        Another::install(&d, "verified-b");
        assert!(d.offer()["boundary"].is_null());
        let p = shared(&d);
        let accounts = p["subscriptionBoundary"]["accounts"].as_array().unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(
            accounts[0]["accountAlias"].as_str().unwrap()
                < accounts[1]["accountAlias"].as_str().unwrap()
        );
        for plan in ["monthly", "studio"] {
            let account = accounts.iter().find(|a| a["planId"] == plan).unwrap();
            assert_eq!(account["turns"], 1);
            assert_eq!(account["currency"], "USD");
            assert_eq!(account["previousRevision"], "1");
            assert_eq!(account["revision"], "1");
        }
        assert!(!d.send("detached", "budget.set", p.clone()).ok);
        d.original();
        let response = d.send("main", "budget.set", p.clone());
        assert!(response.ok, "{response:?}");
        let receipt = response.result.unwrap();
        assert_eq!(
            receipt["subscriptionBoundaryReview"],
            p["subscriptionBoundary"]["review"]
        );
        assert_eq!(receipt["limitNano"], "49");
        assert_eq!(receipt["resetAtMs"], d.next["cycleEndMs"]);
        assert_eq!(receipt["historicalSettledNano"], "20");
        assert!(!d.send("main", "budget.set", p.clone()).ok);
        let s = d.owner.store_guard().unwrap();
        assert_eq!(s.query_budget_status(SCOPE).unwrap().reset_at_ms, Some(200));
        let log: String = s
            .conn
            .query_row(
                "SELECT result FROM audit_log WHERE policy='billing.subscription.boundary.v1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let audit: Value = serde_json::from_str(&log).unwrap();
        assert_eq!(audit["review"], p["subscriptionBoundary"]["review"]);
        assert_eq!(audit["accounts"].as_array().unwrap().len(), 2);
        for record in audit["accounts"].as_array().unwrap() {
            assert_eq!(record["turns"], 1);
            assert_ne!(record["previous"], record["current"]);
        }
        for secret in [
            "verified-a",
            "verified-b",
            "proof-7",
            "test-issuer",
            "receipt-a",
            "remainingNano",
            "signatureHex",
        ] {
            assert!(!p.to_string().contains(secret) && !log.contains(secret));
        }
    }
}

#[test]
fn r301_account_selection_is_not_interchangeable_with_a_single_account_approval() {
    let (d, _) = direct(false, true);
    let legacy = decision(&d);
    Another::install(&d, "verified-b");
    let p = shared(&d);
    let expected = &p["subscriptionBoundary"];
    assert_ne!(legacy["subscriptionBoundary"]["review"], expected["review"]);
    let changed = |key: &str, value: Value| {
        let mut a = expected.clone();
        a[key] = value;
        a
    };
    let mut reversed = expected.clone();
    reversed["accounts"].as_array_mut().unwrap().reverse();
    let mut partial = expected.clone();
    partial["accounts"].as_array_mut().unwrap().pop();
    let mut absent = expected.clone();
    absent.as_object_mut().unwrap().remove("accounts");
    let mut duplicate = expected.clone();
    duplicate["accounts"][1] = expected["accounts"][0].clone();
    let member = |key: &str, value: Value| {
        let mut a = expected.clone();
        a["accounts"][1][key] = value;
        a
    };
    for choice in [
        reversed,
        partial,
        absent,
        duplicate,
        legacy["subscriptionBoundary"].clone(),
        changed("accounts", Value::Null),
        changed("confirmed", json!(false)),
        changed("review", legacy["subscriptionBoundary"]["review"].clone()),
        member("turns", json!(2)),
        member("currency", json!("EUR")),
        member("planId", json!("other")),
        member("revision", json!(1)),
        member("instance", json!("untrusted")),
    ] {
        let mut bad = p.clone();
        bad["subscriptionBoundary"] = choice;
        assert!(!d.send("main", "budget.set", bad).ok);
    }
    d.original();
    assert!(d.send("main", "budget.set", p).ok);
    drop(d);
    let d = Data::new();
    d.pair();
    assert!(lookup(&d).is_err());
    let mut bad = d.params();
    bad["subscriptionBoundary"]["accounts"] = json!([]);
    assert!(!d.send("main", "budget.set", bad).ok);
    d.original();
}

#[test]
fn r301_missing_misaligned_ambiguous_or_wrong_plan_reports_never_fill_a_gap() {
    for variant in [
        "previous",
        "current",
        "duplicate",
        "plan",
        "another issuer",
        "same name",
    ] {
        let (d, _) = direct(false, true);
        let (account, issuer) = match variant {
            "another issuer" => ("verified-b", "other"),
            "same name" => ("verified-a", "other"),
            _ => ("verified-b", "test"),
        };
        if issuer == "other" {
            trust::TEST_ISSUERS.with(|slot| {
                let mut pins: Value =
                    serde_json::from_str(slot.borrow().as_deref().unwrap()).unwrap();
                let mut other = pins[0].clone();
                other["issuer"] = json!(issuer);
                pins.as_array_mut().unwrap().push(other);
                *slot.borrow_mut() = Some(pins.to_string());
            });
        }
        let mut second = Another::new(&d, account, issuer);
        match variant {
            "previous" => {
                second.prior["cycleStartMs"] = json!(99);
                second.bill["cycleStartMs"] = json!(99);
            }
            "current" => {
                second.next["cycleEndMs"] = json!(d.next["cycleEndMs"].as_i64().unwrap() + 1)
            }
            "duplicate" => second.next["reportId"] = d.previous["reportId"].clone(),
            "plan" => second.bill["subscription"]["planId"] = json!("another"),
            _ => {}
        }
        second.settle(&d).unwrap();
        d.install(&second.prior);
        assert!(lookup(&d).unwrap()["boundary"].is_null());
        d.install(&second.next);
        assert!(lookup(&d).unwrap()["boundary"].is_null(), "{variant}");
        d.original();
    }
}

#[test]
fn r301_duplicate_charges_missing_final_receipts_and_equal_net_revisions_are_rechecked() {
    let (d, _) = direct(false, true);
    let mut second = Another::new(&d, "verified-b", "test");
    second.pair(&d);
    let receipt = second.bill["receiptId"].clone();
    second.bill["receiptId"] = json!("receipt-a");
    assert!(second.settle(&d).is_err());
    assert!(lookup(&d).unwrap()["boundary"].is_null());
    second.bill["receiptId"] = receipt;
    second.settle(&d).unwrap();
    let first = shared(&d);
    second.settle(&d).unwrap();
    assert_eq!(first, shared(&d));
    second.bill["revision"] = json!(2);
    second.settle(&d).unwrap();
    let corrected = shared(&d);
    assert_ne!(
        first["subscriptionBoundary"]["review"],
        corrected["subscriptionBoundary"]["review"]
    );
    assert!(!d.send("main", "budget.set", first).ok);
    second.next["revision"] = json!(2);
    d.install(&second.next);
    assert!(!d.send("main", "budget.set", corrected).ok);
    let fresh = shared(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "DELETE FROM fenced_turn_final_costs WHERE receipt_id=?1",
            [second.bill["receiptId"].as_str().unwrap()],
        )
        .unwrap();
    assert!(lookup(&d).unwrap()["boundary"].is_null());
    assert!(!d.send("main", "budget.set", fresh).ok);
    d.original();
}

#[test]
fn r301_shared_vault_epoch_authority_and_audit_failure_cannot_partially_roll_over() {
    let (d, _) = direct(true, true);
    Another::install(&d, "verified-b");
    let p = shared(&d);
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(!d.send("main", "budget.set", p).ok);
    let p = shared(&d);
    d.f.pin(true);
    assert!(!d.send("main", "budget.set", p).ok);
    d.f.pin(false);
    let mut fresh = shared(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_shared_review BEFORE INSERT ON audit_log
           WHEN NEW.policy='billing.subscription.boundary.v1'
           BEGIN SELECT RAISE(ABORT,'audit unavailable'); END;",
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", fresh.clone()).ok);
    d.original();
    fresh
        .as_object_mut()
        .unwrap()
        .remove("subscriptionBoundary");
    fresh["resetAtMs"] = json!(now_ms() + 360000);
    let manual = d.send("main", "budget.set", fresh);
    assert!(manual.ok, "{manual:?}");
    assert!(
        manual
            .result
            .unwrap()
            .get("subscriptionBoundaryReview")
            .is_none()
    );
}

#[test]
fn r301_eight_accounts_are_complete_and_a_ninth_never_produces_a_partial_offer() {
    let (d, _) = direct(false, true);
    for n in 2..=8 {
        Another::install(&d, &format!("team-{n}"));
    }
    let p = shared(&d);
    assert_eq!(
        p["subscriptionBoundary"]["accounts"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    Another::install(&d, "team-9");
    assert!(lookup(&d).unwrap()["boundary"].is_null());
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
}
