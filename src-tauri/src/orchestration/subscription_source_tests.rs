//! Explicit opt-in to dates only. Fixtures supply separate trust tuples and
//! stored dispatch evidence. No provider account is contacted by these tests.
#[path = "subscription_window_tests.rs"]
mod window_tests;

use super::super::super::group_tests::{Another, lookup};
use super::*;

fn authorize(provider: &str, issuer: &str) {
    trust::TEST_ISSUERS.with(|slot| {
        let mut pins: Value = serde_json::from_str(slot.borrow().as_deref().unwrap()).unwrap();
        let mut other = pins[0].clone();
        other["issuer"] = json!(issuer);
        other["provider"] = json!(provider);
        pins.as_array_mut().unwrap().push(other);
        *slot.borrow_mut() = Some(pins.to_string());
    });
}

fn attest(d: &Data, dispatch: &str, raw: &Value) {
    let identity: Identity = serde_json::from_value(raw.clone()).unwrap();
    let s = d.owner.store_guard().unwrap();
    let installed = s.conn.execute(
        "INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
         SELECT id,epoch,'generation-a',?2,103 FROM dispatches WHERE id=?1",
        params![dispatch, serde_json::to_string(&identity).unwrap()]
    ).unwrap();
    assert_eq!(installed, 1);
    s.pin_login_witness(&identity, &"a".repeat(64), 103)
        .unwrap();
}

fn add(d: &Data, provider: &str, account: &str, issuer: &str) -> Another {
    if provider != "claude-code" || issuer != "test" {
        authorize(provider, issuer);
    }
    let mut second = Another::for_provider(d, account, issuer, provider);
    attest(
        d,
        second.bill["dispatchId"].as_str().unwrap(),
        &second.bill["identity"],
    );
    for value in [&mut second.bill, &mut second.prior, &mut second.next] {
        value["currency"] = json!("EUR");
    }
    second.bill["usdSettlement"] = json!({"quote":{"quoteId":"eur-immutable","effectiveAtMs":101,
        "usdNumerator":"2","sourceDenominator":"1"},"grossNano":"50","totalNano":"20"});
    second
}

fn mixed(provider: &str, issuer: &str, turns: usize) -> (Data, Another) {
    let (d, id) = direct(false, true);
    if turns > 1 {
        extend(&d, &id, turns);
    }
    attest(&d, &id, &d.f.identity());
    let second = add(&d, provider, "verified-b", issuer);
    second.settle(&d).unwrap();
    second.pair(&d);
    (d, second)
}

fn start(d: &Data, target: Value) -> Value {
    let status = d
        .send("main", "budget.status", json!({"scopeKey":d.scope}))
        .result
        .unwrap();
    op(
        d,
        json!({"type":"beginSources","scopeKey":d.scope,"target":target,
        "renewalReview":status["renewalReview"]}),
    )
    .unwrap()
}

fn scan(d: &Data) -> Value {
    start(d, json!({"runId":d.run}))
}

fn approve(d: &Data, ready: &Value) -> Value {
    let mut requested = params(d, ready);
    let mut consents = ready["boundary"]["sources"].as_array().unwrap().clone();
    for source in &mut consents {
        source.as_object_mut().unwrap().remove("reported");
        source["confirmed"] = json!(true);
    }
    requested["subscriptionBoundary"]["sourceConsents"] = json!(consents);
    requested
}

#[test]
fn r351_distinct_issuers_or_providers_require_a_new_entry_and_individual_dates() {
    for (provider, issuer) in [("codex", "test"), ("claude-code", "other")] {
        let (d, _) = mixed(provider, issuer, 1);
        assert!(lookup(&d).unwrap()["boundary"].is_null());
        assert_eq!(progress(&d)["status"], "standard");
        let initial = scan(&d);
        assert_eq!(initial["separateSources"], true);
        assert!(initial.get("boundary").is_none());
        let ready = finish(&d, initial);
        let offer = &ready["boundary"];
        assert!(offer.get("provider").is_none() && offer.get("accounts").is_none());
        let rows = offer["sources"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0]["issuerAlias"], rows[1]["issuerAlias"]);
        assert_ne!(rows[0]["review"], rows[1]["review"]);
        assert!(rows[0]["accountAlias"].as_str() < rows[1]["accountAlias"].as_str());
        assert!(
            rows.iter()
                .any(|v| v["currency"] == "EUR" && v["provider"] == provider)
        );
        assert!(
            rows.iter()
                .any(|v| v["currency"] == "USD" && v["provider"] == "claude-code")
        );
        for row in rows {
            assert_eq!(row["startMs"], 200);
            assert_eq!(row["previousStartMs"], 100);
            assert_eq!(row["endMs"], d.next["cycleEndMs"]);
            assert_eq!(row["turns"], 1);
            assert_eq!(
                row["reported"],
                json!({"previousObservedAtMs":107,"previousRemainingNano":"94","observedAtMs":230,"remainingNano":"94"})
            );
            assert!(row.get("confirmed").is_none());
        }
        let wire = offer.to_string();
        for token in [
            "verified-",
            "test-issuer",
            "other",
            "grossNano",
            "totalNano",
            "usdSettlement",
        ] {
            assert!(!wire.contains(token), "{wire}");
        }
        let approved = approve(&d, &ready);
        assert!(!approved.to_string().contains("remainingNano"));
        assert!(!d.send("detached", "budget.set", approved.clone()).ok);
        d.original();
        let result = d.send("main", "budget.set", approved.clone());
        assert!(result.ok, "{result:?}");
        let body = result.result.unwrap();
        assert_eq!(body["subscriptionBoundaryReview"], offer["review"]);
        assert_eq!(body["historicalSettledNano"], "30");
        assert_eq!(body["limitNano"], "49");
        assert!(!d.send("main", "budget.set", approved).ok);
        let raw: String = d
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
        let audit: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            audit["sourceReviews"],
            json!([rows[0]["review"], rows[1]["review"]])
        );
        assert_eq!(audit["verifiedTurns"], 2);
        for token in [
            "verified-",
            "other",
            "test-issuer",
            "issuerAlias",
            "accountAlias",
        ] {
            assert!(!raw.contains(token));
        }
    }
}

#[test]
fn r351_no_legacy_partial_duplicate_spliced_or_false_consent_can_be_accepted() {
    let (d, _) = mixed("claude-code", "other", 1);
    let old = finish(&d, scan(&d));
    for variant in [
        "skip",
        "ticket",
        "legacy",
        "duplicate",
        "one",
        "reorder",
        "decline",
        "change",
        "reuse",
        "extra",
    ] {
        let view = finish(&d, scan(&d));
        let mut p = approve(&d, &view);
        let decision = &mut p["subscriptionBoundary"];
        let mut consents = decision["sourceConsents"]
            .take()
            .as_array()
            .unwrap()
            .clone();
        match variant {
            "ticket" => {
                decision.as_object_mut().unwrap().remove("batch");
            }
            "legacy" => {
                decision["accounts"] = json!(consents);
            }
            "duplicate" => consents[1] = consents[0].clone(),
            "one" => {
                consents.pop();
            }
            "reorder" => consents.reverse(),
            "decline" => consents[1]["confirmed"] = json!(false),
            "change" => {
                consents[0]["endMs"] = json!(view["boundary"]["endMs"].as_i64().unwrap() + 1)
            }
            "reuse" => consents[0]["review"] = old["boundary"]["sources"][0]["review"].clone(),
            "extra" => consents[0]["reported"] = view["boundary"]["sources"][0]["reported"].clone(),
            _ => {}
        }
        if matches!(variant, "skip" | "legacy") {
            decision.as_object_mut().unwrap().remove("sourceConsents");
        } else {
            decision["sourceConsents"] = json!(consents);
        }
        assert!(!d.send("main", "budget.set", p).ok, "{variant}");
        if variant != "ticket" {
            assert!(
                !d.send("main", "budget.set", approve(&d, &view)).ok,
                "{variant}"
            );
        }
        d.original();
    }
}

#[test]
fn r351_missing_pins_ambiguous_accounts_different_dates_and_same_sources_stay_separate() {
    for variant in [
        "missing",
        "identity",
        "same",
        "end",
        "start",
        "duplicate",
        "unrelated",
    ] {
        let (d, id) = direct(false, true);
        if variant != "missing" {
            attest(&d, &id, &d.f.identity());
        }
        let alias = if variant == "identity" {
            "verified-a"
        } else {
            "verified-b"
        };
        let issuer = if variant == "same" { "test" } else { "other" };
        let mut second = add(&d, "claude-code", alias, issuer);
        if variant == "end" {
            second.next["cycleEndMs"] = json!(d.next["cycleEndMs"].as_i64().unwrap() + 1);
        }
        if variant == "start" {
            second.prior["cycleStartMs"] = json!(99);
            second.bill["cycleStartMs"] = json!(99);
        }
        if variant == "duplicate" {
            second.next["reportId"] = d.previous["reportId"].clone();
        }
        second.settle(&d).unwrap();
        second.pair(&d);
        if variant == "unrelated" {
            d.owner.store_guard().unwrap().conn.execute(
                "UPDATE tasks SET depth=1 WHERE id=(SELECT task_id FROM dispatches WHERE id=?1)",[id]).unwrap();
        }
        let response = step(&d, &scan(&d)).unwrap();
        assert_eq!(response["status"], "absent", "{variant}");
        assert!(response.get("boundary").is_none() && response.get("ticket").is_none());
        if variant == "same" {
            assert!(lookup(&d).unwrap()["boundary"]["accounts"].is_array());
        }
        d.original();
    }
}

#[test]
fn r351_changes_to_reports_witnesses_authorities_and_vault_epoch_require_new_consent() {
    let (d, mut second) = mixed("codex", "other", 1);
    let ready = finish(&d, scan(&d));
    second.next["revision"] = json!(2);
    d.install(&second.next);
    assert!(!d.send("main", "budget.set", approve(&d, &ready)).ok);
    let ready = finish(&d, scan(&d));
    d.owner.on_vault_locked(now_ms()).unwrap();
    d.owner.on_vault_unlocked();
    assert!(!d.send("main", "budget.set", approve(&d, &ready)).ok);
    let ready = finish(&d, scan(&d));
    d.f.pin(false);
    assert!(!d.send("main", "budget.set", approve(&d, &ready)).ok);
    authorize("codex", "other");
    let fresh = finish(&d, scan(&d));
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*'",
            [],
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", approve(&d, &fresh)).ok);
    d.original();
}

#[test]
fn r351_large_period_never_exposes_a_subset_and_preserves_existing_signed_settlements() {
    let (d, _) = mixed("codex", "other", 128);
    let a = step(&d, &scan(&d)).unwrap();
    assert_eq!(a["checked"], 16);
    assert_eq!(a["turns"], 129);
    assert_eq!(a["separateSources"], true);
    assert!(a.get("boundary").is_none());
    op(&d, json!({"type":"cancel","ticket":a["ticket"]})).unwrap();
    assert!(step(&d, &a).is_err());
    let ready = finish(&d, scan(&d));
    let rows = ready["boundary"]["sources"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|r| r["turns"] == 128));
    let p = approve(&d, &ready);
    unrelated(&d, "901");
    let result = d.send("main", "budget.set", p);
    assert!(result.ok, "{result:?}");
    assert_eq!(result.result.unwrap()["historicalSettledNano"], "1300");
}

#[test]
fn r351_independent_trigger_requires_current_occurrences_and_the_correct_target() {
    for kind in ["webhook", "cron"] {
        let schedule = Schedule::new(kind);
        let d = &schedule.d;
        authorize("claude-code", "other");
        schedule.occur("verified-a");
        if kind == "cron" {
            let a = start(d, json!({"trigger":schedule.target()}));
            assert_eq!(a["status"], "absent");
            assert!(a.get("ticket").is_none());
            d.original();
            continue;
        }
        schedule.change("UPDATE runs SET state='settled' WHERE project_id='scheduled-project' AND state='active'");
        schedule.occur_as("verified-b", "other");
        assert!(schedule.read().is_null());
        let mut target = json!({"trigger":schedule.target()});
        target["runId"] = json!(d.run);
        let status = schedule.request();
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"generation-a","action":{
            "type":"periodScan","operation":{"type":"beginSources","scopeKey":d.scope,
            "target":target,"renewalReview":status["renewalReview"]}}}))
            .is_err()
        );
        let target = json!({"trigger":schedule.target()});
        let stale = finish(d, start(d, target.clone()));
        assert_eq!(
            stale["boundary"]["coverage"],
            json!({"turns":2,"occurrences":2})
        );
        schedule.change("UPDATE automation_triggers SET updated_at_ms=updated_at_ms+1");
        assert!(!d.send("main", "budget.set", approve(d, &stale)).ok);
        d.original();
        let fresh = finish(d, start(d, target));
        let result = d.send("main", "budget.set", approve(d, &fresh));
        assert!(result.ok, "{result:?}");
    }
}
