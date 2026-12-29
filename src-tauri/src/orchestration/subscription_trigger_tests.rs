use super::*;
use crate::orchestration::{automation_rt::TriggerFireOutcome, billing_admission};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

const PROJECT: &str = "scheduled-project";
const VAULT_REF: &str = "vault:3083c380-f88c-436c-a5c3-447bd289b779";

struct Schedule {
    d: Data,
    id: String,
    kind: &'static str,
}

impl Schedule {
    fn new(kind: &'static str) -> Self {
        let (mut d, _) = direct(false, true);
        d.run = d
            .owner
            .commit(|s| {
                s.create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: PROJECT.into(),
                        base_ref: "main".into(),
                        objective: "origin".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    100,
                )
                .map(|r| r.0)
            })
            .unwrap();
        let id = if kind == "cron" {
            format!("cron-{}", d.run)
        } else {
            "receipt-hook".into()
        };
        d.scope = format!("trigger:{id}");
        let mut args = json!({"id":id,"kind":kind,"projectId":PROJECT,"timezone":"UTC",
            "schedule":"* * * * *","templateObjective":"review","leadAgent":"Claude Code",
            "baseRef":"main","budgetScopeKey":d.scope,"estimatedTurnNano":"20","turnMode":"strict"});
        if kind == "webhook" {
            args["secretRef"] = json!(VAULT_REF);
        }
        let registered = d.send("main", "trigger.register", args);
        assert!(registered.ok, "{registered:?}");
        let archived = d.send("main", "run.archive", json!({"runId":d.run}));
        assert!(archived.ok, "{archived:?}");
        d.owner
            .commit(|s| {
                s.set_budget_policy(&d.scope, 100, Some(200), 101)
                    .map(|_| ())
            })
            .unwrap();
        Self { d, id, kind }
    }

    fn target(&self) -> Value {
        json!({"id":self.id,"kind":self.kind,"projectId":PROJECT})
    }

    fn request(&self) -> Value {
        let before = self
            .d
            .send("main", "budget.status", json!({"scopeKey":self.d.scope}))
            .result
            .unwrap();
        json!({"type":"triggerBoundary","trigger":self.target(),"scopeKey":self.d.scope,
            "renewalReview":before["renewalReview"],"includeAccounts":true})
    }

    fn read(&self) -> Value {
        let result = call(&self.d.owner, self.request()).unwrap();
        assert_eq!(result["trigger"], self.target());
        assert_eq!(result["status"], "triggerBoundary");
        assert!(result.get("runId").is_none());
        result["boundary"].clone()
    }

    fn params(&self) -> Value {
        let request = self.request();
        let offer = self.read();
        assert_eq!(offer["startMs"], 200, "{offer}");
        let mut decision = json!({"trigger":self.target(),"review":offer["review"],
            "coverage":offer["coverage"],"confirmed":true});
        if let Some(group) = offer.get("accounts") {
            decision["accounts"] = group.clone();
        }
        json!({"scopeKey":self.d.scope,"limitNano":"49","renewExpectedResetAtMs":200,
            "renewalReview":request["renewalReview"],"resetAtMs":offer["endMs"],
            "subscriptionBoundary":decision})
    }

    fn change(&self, sql: &str) {
        let s = self.d.owner.store_guard().unwrap();
        assert!(s.conn.execute(sql, []).unwrap() > 0, "{sql}");
    }

    fn fire(
        &self,
        s: &mut OrchestrationStore,
        delivery: &str,
    ) -> Result<String, OrchestrationError> {
        let conditions = s.evaluate_trigger_host_conditions_at(&self.id, false, 102)?;
        assert!(!conditions.active_run_exists && conditions.budget_ok && conditions.credentials_ok);
        let outcome = if self.kind == "cron" {
            s.fire_cron_trigger(
                &self.id,
                0,
                conditions.active_run_exists,
                conditions.credentials_ok,
                conditions.budget_ok,
                102,
            )?
        } else {
            let raw = json!({"triggerId":self.id,"deliveryId":delivery,"sentAtSec":0,"ref":"main"})
                .to_string();
            let secret = b"disposable-unit-key";
            let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
            mac.update(raw.as_bytes());
            let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
            s.ingest_webhook_delivery(
                &self.id,
                delivery,
                secret,
                raw.as_bytes(),
                &sig,
                0,
                conditions.credentials_ok,
                conditions.budget_ok,
                102,
            )?
        };
        let TriggerFireOutcome::CreatedRun { run_id } = outcome else {
            panic!("{outcome:?}")
        };
        Ok(run_id)
    }

    fn occur(&self, account: &str) -> String {
        self.occur_as(account, "test")
    }

    fn occur_as(&self, account: &str, issuer: &str) -> String {
        self.occur_until(account, issuer, 200)
    }

    fn occur_until(&self, account: &str, issuer: &str, boundary: i64) -> String {
        let d = &self.d;
        let mut identity = d.f.identity();
        identity["issuer"] = json!(issuer);
        if account != "verified-a" {
            identity["account"] = json!(account);
            identity["instance"] = json!("second");
            identity["proofId"] = json!("another-proof");
        }
        let login: Identity = serde_json::from_value(identity.clone()).unwrap();
        let session = format!("trigger-session-{account}");
        let native = format!("trigger-turn-{account}");
        let (run, dispatch) = d
            .owner
            .commit(|s| {
                let run = self.fire(s, account)?;
                let claim = s.claim_next(103)?.unwrap();
                let id = claim.dispatch_id;
                s.mark_dispatch_active(&id, 104)?;
                // Supply the stored supervisor attestation for this unit fixture.
                // No real login, Webhook listener, executable or external IO.
                let encoded = serde_json::to_string(&login).unwrap();
                s.conn
                    .execute(
                        "INSERT INTO dispatch_billing_pins(dispatch_id,epoch,
                           profile_generation,identity_json,verified_at_ms)
                         VALUES(?1,?2,'generation-a',?3,103)",
                        params![id, claim.epoch, encoded],
                    )
                    .unwrap();
                s.pin_login_witness(&login, &"b".repeat(64), 103)?;
                s.bind_billing_identity(&id, "claude-code", &session, Some(&login), 104)?;
                s.conn
                    .execute(
                        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
                               native_session_ref,workspace_identity,updated_at)
                             VALUES('sess-'||?1,?1,'claude-code','fixture',?2,?3,'worktree',104)",
                        params![id, account, session],
                    )
                    .unwrap();
                s.record_reservation_request_link(
                    &id,
                    "turn-1",
                    Some("turn-1"),
                    Some(&native),
                    Some(account),
                    104,
                )?;
                s.fence_stopped_actor(&id, Some(claim.epoch), &exit(false), 105)?;
                s.fence_stopped_actor(&id, Some(claim.epoch), &exit(true), 106)?;
                Ok((run, id))
            })
            .unwrap();
        let mut bill = d.f.invoice(&dispatch);
        bill["identity"] = identity.clone();
        bill["cycleEndMs"] = json!(boundary);
        bill["nativeSession"] = json!(session);
        bill["nativeTurn"] = json!(native);
        bill["receiptId"] = json!(format!("receipt-{account}"));
        bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
        bill["totalNano"] = json!("10");
        d.owner
            .store_guard()
            .unwrap()
            .import_statement(
                &AuthenticatedPrincipal::desktop_human("main", 110),
                &json!({"statement":d.f.sign(trust::INVOICE_DOMAIN,&bill)}),
                false,
                110,
            )
            .unwrap();
        if account != "verified-a" {
            for mut b in [d.previous.clone(), d.next.clone()] {
                if b["cycleStartMs"] == 100 {
                    b["cycleEndMs"] = json!(boundary);
                    if boundary != 200 {
                        b["observedAtMs"] = json!(115);
                        b["issuedAtMs"] = json!(116);
                        b["usedNano"] = json!("7");
                        b["remainingNano"] = json!("93");
                    }
                } else {
                    b["cycleStartMs"] = json!(boundary);
                }
                b["identity"] = identity.clone();
                b["dispatchId"] = json!(dispatch);
                b["reportId"] = json!(format!("b-{}", b["reportId"].as_str().unwrap()));
                d.install(&b);
            }
        }
        run
    }
}

#[test]
fn r311_real_cron_and_webhook_occurrences_can_close_their_own_budget_after_archival() {
    for kind in ["cron", "webhook"] {
        let schedule = Schedule::new(kind);
        let d = &schedule.d;
        assert!(schedule.read().is_null());
        schedule.occur("verified-a");
        let p = schedule.params();
        assert_eq!(
            p["subscriptionBoundary"]["coverage"],
            json!({"occurrences":1,"turns":1})
        );
        let result = call(
            &d.owner,
            json!({"type":"boundary","runId":d.run,"scopeKey":d.scope,
            "renewalReview":p["renewalReview"]}),
        );
        assert!(result.is_err());
        assert!(!d.send("detached", "budget.set", p.clone()).ok);
        d.original();
        let closed = d.send("main", "budget.set", p.clone());
        assert!(closed.ok, "{closed:?}");
        let receipt = closed.result.unwrap();
        assert_eq!(receipt["historicalSettledNano"], "10");
        assert_eq!(receipt["resetAtMs"], d.next["cycleEndMs"]);
        assert_eq!(
            receipt["subscriptionBoundaryReview"],
            p["subscriptionBoundary"]["review"]
        );
        assert!(!d.send("main", "budget.set", p.clone()).ok);
        let s = d.owner.store_guard().unwrap();
        let archived: bool = s
            .conn
            .query_row(
                "SELECT state='archived' FROM runs WHERE id=?1",
                [&d.run],
                |r| r.get(0),
            )
            .unwrap();
        assert!(archived);
        let audit: String = s
            .conn
            .query_row(
                "SELECT result FROM audit_log WHERE policy='billing.subscription.boundary.v1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let saved: Value = serde_json::from_str(&audit).unwrap();
        assert_eq!(saved["coverage"], p["subscriptionBoundary"]["coverage"]);
        for secret in [
            VAULT_REF,
            "verified-a",
            "proof-7",
            "trigger-session",
            "payload_sha256",
            "secretRef",
        ] {
            assert!(!p.to_string().contains(secret) && !audit.contains(secret));
        }
    }
}

#[test]
fn r311_run_and_trigger_approvals_are_mutually_exclusive_even_for_identical_dates() {
    let schedule = Schedule::new("cron");
    schedule.occur("verified-a");
    let d = &schedule.d;
    schedule.change("UPDATE runs SET state='active' WHERE objective='origin'");
    let plain = d.offer();
    let p = schedule.params();
    let approved = &p["subscriptionBoundary"];
    assert!(plain["boundary"]["review"].is_string());
    assert_ne!(plain["boundary"]["review"], approved["review"]);
    let mut fake = schedule.request();
    fake["runId"] = json!(d.run);
    assert!(
        serde_json::from_value::<Request>(json!({"generation":"generation-a","action":fake}))
            .is_err()
    );
    for (key, value) in [
        ("runId", json!(d.run)),
        ("runId", Value::Null),
        ("trigger", Value::Null),
        ("coverage", json!({"occurrences":2,"turns":1})),
        ("coverage", Value::Null),
        ("review", plain["boundary"]["review"].clone()),
    ] {
        let mut bad = p.clone();
        bad["subscriptionBoundary"][key] = value;
        assert!(!d.send("main", "budget.set", bad).ok);
    }
    let mut run = p.clone();
    run["subscriptionBoundary"] =
        json!({"runId":d.run,"confirmed":true,"review":approved["review"]});
    assert!(!d.send("main", "budget.set", run).ok);
    d.original();
}

#[test]
fn r311_target_change_vault_and_schedule_toggle_each_require_fresh_review() {
    let schedule = Schedule::new("webhook");
    schedule.occur("verified-a");
    let d = &schedule.d;
    let p = schedule.params();
    for (field, value) in [("id", "other"), ("kind", "cron"), ("projectId", "other")] {
        let mut request = schedule.request();
        request["trigger"][field] = json!(value);
        assert!(call(&d.owner, request).is_err());
        let mut forged = p.clone();
        forged["subscriptionBoundary"]["trigger"][field] = json!(value);
        assert!(!d.send("main", "budget.set", forged).ok);
    }
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(!d.send("main", "budget.set", p).ok);
    let current = schedule.params();
    assert!(
        d.send(
            "main",
            "trigger.register",
            json!({"id":schedule.id,"enabled":false})
        )
        .ok
    );
    assert!(!d.send("main", "budget.set", current).ok);
    d.original();
    let fresh = schedule.params();
    assert!(d.send("main", "budget.set", fresh).ok);
    let items = d.send("main", "trigger.list", json!({})).result.unwrap();
    assert_eq!(items["triggers"][0]["enabled"], false);
}

#[test]
fn r311_missing_dispatch_witness_funding_lineage_or_fired_receipt_invalidates_the_whole_period() {
    for (kind, sql) in [
        ("cron", "UPDATE automation_triggers SET last_slot_sec=NULL"),
        (
            "cron",
            "UPDATE tasks SET branch='other' WHERE json_extract(spec_json,'$.kind')='cron'",
        ),
        (
            "cron",
            "UPDATE automation_run_budgets SET estimated_nano='21'",
        ),
        ("cron", "UPDATE automation_triggers SET owner='other'"),
        (
            "webhook",
            "UPDATE webhook_deliveries SET state='blocked_budget'",
        ),
        (
            "webhook",
            "UPDATE webhook_deliveries SET payload_sha256='invalid'",
        ),
        ("webhook", "DELETE FROM dispatch_billing_pins"),
        (
            "webhook",
            "DELETE FROM settings WHERE key LIKE 'provider.witness.%'",
        ),
        (
            "webhook",
            "UPDATE automation_triggers SET config_json=json_remove(config_json,'$.secretRef')",
        ),
        (
            "webhook",
            "UPDATE automation_triggers SET config_json=json_set(config_json,'$.requiredCredentialKey','other')",
        ),
    ] {
        let schedule = Schedule::new(kind);
        schedule.occur("verified-a");
        let d = &schedule.d;
        let p = schedule.params();
        schedule.change(sql);
        assert!(!d.send("main", "budget.set", p).ok, "{sql}");
        assert!(
            !call(&d.owner, schedule.request()).is_ok_and(|r| r["boundary"].is_object()),
            "{sql}"
        );
        d.original();
    }
}

#[test]
fn r311_historical_login_is_exactly_bound_to_the_template_and_occurrence() {
    let schedule = Schedule::new("webhook");
    let actual = schedule.occur("verified-a");
    let d = &schedule.d;
    let key =
        billing_admission::proof_key(&serde_json::from_value(d.f.identity()).unwrap()).unwrap();
    let bind = |proof: &str| {
        d.owner.store_guard().unwrap().conn.execute(
            "UPDATE automation_triggers SET config_json=json_set(config_json,'$.billingProof',?1)",
            [proof]
        ).unwrap();
    };
    let previous = schedule.params();
    bind(&key);
    assert!(schedule.read().is_null());
    assert!(!d.send("main", "budget.set", previous).ok);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "INSERT INTO automation_billing_pins(run_id,proof_key) VALUES(?1,?2)",
            params![actual, key],
        )
        .unwrap();
    let pinned = schedule.params();
    bind(&"e".repeat(64));
    assert!(schedule.read().is_null());
    assert!(!d.send("main", "budget.set", pinned).ok);
    d.original();
}

#[test]
fn r311_two_webhook_occurrences_preserve_account_coverage_and_reject_receipt_reassignment() {
    let schedule = Schedule::new("webhook");
    schedule.occur("verified-a");
    let first = schedule.params();
    schedule.change(
        "UPDATE runs SET state='settled' WHERE project_id='scheduled-project' AND state='active'",
    );
    schedule.occur("verified-b");
    let d = &schedule.d;
    let p = schedule.params();
    assert_eq!(
        p["subscriptionBoundary"]["coverage"],
        json!({"occurrences":2,"turns":2})
    );
    assert_eq!(
        p["subscriptionBoundary"]["accounts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(!d.send("main", "budget.set", first).ok);
    let mut bad = p.clone();
    bad["subscriptionBoundary"]["accounts"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(!d.send("main", "budget.set", bad).ok);
    schedule.change("UPDATE tasks SET branch='webhook/receipt-hook/verified-a',spec_json=json_set(spec_json,'$.deliveryId','verified-a') WHERE json_extract(spec_json,'$.deliveryId')='verified-b'");
    assert!(schedule.read().is_null());
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
}

#[path = "subscription_scan_tests.rs"]
mod scan_tests;
