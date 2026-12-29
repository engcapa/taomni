//! Explicit all-project decisions on the production account budget path.
//! Signed data and the desktop principal are isolated test fixtures.
use super::*;
#[path = "subscription_project_authority_tests.rs"]
mod authority;
#[path = "subscription_project_fixture.rs"]
mod fx;
#[cfg(target_os = "linux")]
#[path = "subscription_project_hosted.rs"]
mod hosted;

#[path = "subscription_rotation_tests.rs"]
mod rotations;

const OTHER: &str = "/private/research/Hidden-Project";

#[test]
fn r536_independent_projects_and_leads_share_one_original_account_without_exposing_paths() {
    let (d, _) = fx::seed_anchor(1);
    let other = fx::contribute(&d, OTHER, "Codex", &d.f.identity());
    let companion = fx::contribute(&d, OTHER, "Claude Code", &d.f.identity());
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE runs SET state='settled',settled_at=170 WHERE id=?1",
            [&other.run],
        )
        .unwrap();
    update(&d, 21);
    let ready = fx::preview(&d);
    let offer = &ready["boundary"];
    let rows = offer["runs"].as_array().unwrap();
    let projects = offer["projects"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(projects.len(), 2);
    assert_eq!(offer["receipt"]["projects"], 2);
    assert_eq!(offer["receipt"]["runs"], 3);
    assert_eq!(offer["receipt"]["accounts"], 1);
    assert_eq!(offer["receipt"]["reports"], 2);
    assert_eq!(offer["receipt"]["turns"], 3);
    assert_eq!(offer["accounts"][0]["provider"], "claude-code");
    assert!(
        rows.windows(2)
            .all(|p| p[0]["runId"].as_str() < p[1]["runId"].as_str())
    );
    assert!(projects[0]["projectAlias"].as_str() < projects[1]["projectAlias"].as_str());
    let row = |run: &str| rows.iter().find(|item| item["runId"] == run).unwrap();
    let first = row(&d.run);
    let second = row(&other.run);
    let third = row(&companion.run);
    assert_eq!(first["leadAgent"], "claude-code");
    assert_eq!(second["state"], "settled");
    assert_eq!(second["leadAgent"], "codex");
    assert_eq!(third["leadAgent"], "claude-code");
    assert_eq!(second["projectAlias"], third["projectAlias"]);
    assert_ne!(first["projectAlias"], second["projectAlias"]);
    let mut reviews = std::collections::BTreeSet::new();
    for item in rows.iter().chain(projects.iter()) {
        assert_eq!(item["projectAlias"].as_str().unwrap().len(), 16);
        assert!(reviews.insert(item["review"].as_str().unwrap()));
    }
    for item in projects {
        let n = if item["projectAlias"] == first["projectAlias"] {
            1
        } else {
            2
        };
        assert_eq!(item["runs"], n);
        assert_eq!(item["turns"], n);
        assert_eq!(item["netNano"], (n * 10).to_string());
        assert_eq!(item["coveredNano"], (n * 7).to_string());
    }
    for secret in [
        OTHER,
        "private contribution",
        "private objective",
        "proof-7",
        "instance-verified",
        "signatureHex",
        "session-",
    ] {
        assert!(!offer.to_string().contains(secret), "{secret}");
    }
    let message = fx::approved(&d, &ready);
    let set = d.send("main", "budget.set", message.clone());
    assert!(set.ok, "{set:?}");
    let receipt = set.result.unwrap();
    assert_eq!(receipt["scopeKey"], d.scope);
    assert_eq!(receipt["subscriptionRollover"], offer["receipt"]);
    assert_eq!(receipt["closedPeriods"][0]["closingSettledNano"], "30");
    assert_eq!(receipt["resetAtMs"], offer["terms"]["resetAtMs"]);
    assert_ne!(receipt["resetAtMs"], d.next["cycleEndMs"]);
    assert!(!d.send("main", "budget.set", message).ok);
    let audit = fx::history(&d);
    assert_eq!(audit["receipt"], offer["receipt"]);
    assert_eq!(audit["projectReviews"].as_array().unwrap().len(), 2);
    assert_eq!(audit["runReviews"].as_array().unwrap().len(), 3);
    for secret in [
        d.run.as_str(),
        other.run.as_str(),
        companion.run.as_str(),
        OTHER,
        "projectAlias",
        "leadAgent",
        "proof-7",
        "verified-a",
        "session",
        "identity",
        "signatureHex",
        "monthly",
    ] {
        assert!(!audit.to_string().contains(secret), "{secret}");
    }
}

#[test]
fn r536_same_project_with_distinct_trusted_leads_and_different_projects_with_one_lead_are_explicit()
{
    for (project, lead, expected) in [("project", "Codex", 1), (OTHER, "Claude Code", 2)] {
        let (d, _) = fx::data(1, project, lead);
        let mut old = run(&d);
        old["type"] = json!("beginAccountRuns");
        fx::denied(&d, old);
        let view = fx::preview(&d);
        assert_eq!(view["boundary"]["receipt"]["projects"], expected);
        assert_eq!(view["boundary"]["receipt"]["runs"], 2);
        assert!(d.send("main", "budget.set", fx::approved(&d, &view)).ok);
    }
    let (d, _) = fx::data(1, "project", "Claude Code");
    fx::denied(&d, fx::opening(&d));
    let mut narrow = run(&d);
    narrow["type"] = json!("beginAccountRuns");
    let ready = finish(&d, op(&d, narrow).unwrap());
    assert!(ready.get("allProjects").is_none());
    assert!(ready["boundary"].get("projects").is_none());
    for row in ready["boundary"]["runs"].as_array().unwrap() {
        assert!(row.get("projectAlias").is_none() && row.get("leadAgent").is_none());
    }
}

#[test]
fn r536_original_wildcard_and_a_funded_active_anchor_are_mandatory_before_any_offer() {
    let (d, other) = fx::data(1, OTHER, "Codex");
    for scope in [
        d.scope.replace("run:*", &format!("run:{}", d.run)),
        d.scope.replace("verified-a", "*"),
        d.scope.replace("src:claude-code", "src:*"),
        d.scope.replace("env:local", "env:*"),
        d.scope.replace("reset:200", "reset:0200"),
    ] {
        let mut start = fx::opening(&d);
        start["scopeKey"] = json!(scope);
        assert!(op(&d, start).is_err());
    }
    let mut inactive = fx::opening(&d);
    inactive["allProjects"] = json!(false);
    assert!(op(&d, inactive).is_err());
    for kind in ["beginAccountRuns", "beginAccountProjects"] {
        let mut action = fx::opening(&d);
        action["type"] = json!(kind);
        if kind == "beginAccountProjects" {
            action.as_object_mut().unwrap().remove("allProjects");
        }
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"generation-a",
            "action":{"type":"periodScan","operation":action}}))
            .is_err()
        );
    }
    let mut automated = fx::opening(&d);
    automated["target"] = json!({"trigger":{"kind":"cron","id":"daily","projectId":"project"}});
    assert!(op(&d, automated).is_err());
    let empty = d
        .owner
        .commit(|s| {
            Ok(s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "unused".into(),
                    base_ref: "main".into(),
                    objective: "No contributions".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                110,
            )?
            .0)
        })
        .unwrap();
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE runs SET state='settled',settled_at=170 WHERE id=?1",
            [&other.run],
        )
        .unwrap();
    for id in [&empty, &other.run] {
        let mut start = fx::opening(&d);
        start["target"] = json!({"runId":id});
        fx::denied(&d, start);
    }
    let approved = fx::decision(&d);
    assert!(d.send("main", "budget.set", approved).ok);
}

#[test]
fn r536_ordered_account_project_and_run_attestations_are_separate_and_ticket_specific() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    let previous = fx::decision(&d);
    for n in 0..16 {
        let mut p = fx::decision(&d);
        let correct = p.clone();
        let b = &mut p["subscriptionBoundary"];
        match n {
            0 => {
                b.as_object_mut().unwrap().remove("allProjects");
            }
            1 => b["allProjects"] = json!(false),
            2 => {
                b.as_object_mut().unwrap().remove("projectConsents");
            }
            3 => b["projectConsents"][0]["confirmed"] = json!(false),
            4 => b["projectConsents"].as_array_mut().unwrap().reverse(),
            5 => b["projectConsents"][0] = b["projectConsents"][1].clone(),
            6 => b["projectConsents"][0]["projectAlias"] = json!("bad"),
            7 => b["projectConsents"] = previous["subscriptionBoundary"]["projectConsents"].clone(),
            8 => b["runConsents"][0]["projectAlias"] = b["runConsents"][1]["projectAlias"].clone(),
            9 => b["runConsents"][0]["leadAgent"] = b["runConsents"][1]["leadAgent"].clone(),
            10 => b["runConsents"][1]["confirmed"] = json!(false),
            11 => b["accountConsents"][0]["confirmed"] = json!(false),
            12 => b["allRuns"] = json!(false),
            13 => b["runConsents"].as_array_mut().unwrap().reverse(),
            14 => p["limitNano"] = json!("201"),
            _ => p["resetAtMs"] = json!(d.next["cycleEndMs"]),
        }
        assert!(!d.send("main", "budget.set", p).ok, "{n}");
        assert!(!d.send("main", "budget.set", correct).ok, "{n}");
        fx::preserved(&d);
    }
}

#[test]
fn r536_project_review_keeps_pending_spend_frozen_until_the_actual_dispatch_is_reconciled() {
    let (d, id) = fx::seed_anchor(1);
    fx::contribute(&d, OTHER, "Codex", &d.f.identity());
    d.owner
        .commit(|s| {
            s.reserve_budget_turn(&d.scope, &id, "held", Some(20), true, 104)?;
            s.record_reservation_request_link(
                &id,
                "held",
                Some("held"),
                Some("native-held"),
                Some("request-held"),
                104,
            )?;
            let mut bill = d.f.invoice(&id);
            bill["reservationTurnId"] = json!("held");
            bill["nativeTurn"] = json!("native-held");
            bill["receiptId"] = json!("invoice-held");
            bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
            bill["totalNano"] = json!("10");
            s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 110)?;
            Ok(())
        })
        .unwrap();
    update(&d, 21);
    let mut start = fx::opening(&d);
    assert!(
        start["terms"]
            .as_object_mut()
            .unwrap()
            .remove("carryReview")
            .is_some()
    );
    assert!(op(&d, start).is_err());
    let mut rejected = fx::decision(&d);
    rejected["subscriptionBoundary"]["carryConfirmed"] = json!(false);
    assert!(!d.send("main", "budget.set", rejected).ok);
    fx::preserved(&d);
    let result = d.send("main", "budget.set", fx::decision(&d));
    assert!(result.ok, "{result:?}");
    let accepted = result.result.unwrap();
    assert_eq!(accepted["subscriptionRollover"]["held"], 1);
    assert_eq!(accepted["previousPeriodUnresolved"], true);
    assert_eq!(accepted["closedPeriods"][0]["closingReservedNano"], "20");
    d.owner
        .commit(|s| {
            assert!(
                s.reserve_budget_turn(&d.scope, "after", "new", Some(1), true, now_ms())
                    .is_err()
            );
            s.settle_dispatch_budgets(&id, "unknown", now_ms())?;
            s.reconcile_dispatch_budgets_from_ledger(&id, now_ms())?;
            Ok(())
        })
        .unwrap();
    let later = status(&d);
    assert_eq!(later["previousPeriodUnresolved"], false);
    assert_eq!(later["lateSettledCarryNano"], "10");
    assert_eq!(later["closedPeriods"][0], accepted["closedPeriods"][0]);
}
