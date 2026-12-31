//! Hosted Linux only. An actual sampled claim on each side of a quiet
//! appointment. No live issuer, provider account or worker is contacted.
use super::*;

fn fixture(shared: bool) -> (Data, i64, PathBuf) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let f = Fixture::new();
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let old = f.identity();
    let mut middle = old.clone();
    middle["generation"] = json!(4);
    middle["proofId"] = json!("no-local-claims");
    let mut active = old.clone();
    active["generation"] = json!(5);
    active["proofId"] = json!("current-proof");
    let start = now_ms() - 60_000;
    let first = now_ms() + 10_000;
    let second = first + 8_000;
    let reset = second + 8_000;
    let end = second + 600_000;
    install(&profile, &f, &old, None, b"initial", 0, first);
    let idle = install(
        &profile,
        &f,
        &middle,
        Some("silent-login"),
        b"unused",
        first,
        second,
    );
    install(
        &profile,
        &f,
        &active,
        Some("latest-login"),
        b"active",
        second,
        end + 60_000,
    );
    let scope = build_budget_scope_key("verified-a", PROVIDER, "local", "*", Some(reset));
    owner
        .commit(|s| {
            s.set_budget_policy(&scope, 100, Some(reset), now_ms())?;
            Ok(())
        })
        .unwrap();
    let (run, previous) = contribute(
        &owner,
        &f,
        &old,
        "first",
        start,
        if shared { end } else { first },
    );
    let inventory = choose(&owner, json!({}));
    assert_eq!(inventory["windowSeries"].as_array().unwrap().len(), 2);
    let booked = choose(
        &owner,
        json!({"rotate":{"confirmed":true,"review":inventory["review"],
        "action":{"kind":"scheduleSeries","windows":inventory["windowSeries"]}}}),
    );
    assert_eq!(booked["rotationReceipt"]["atMs"], first);
    after(first);
    owner
        .commit(|store| {
            assert!(billing_admission::claim(store, true, now_ms())?.is_none());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        choose(&owner, json!({}))["items"][0]["credentialGeneration"],
        "4"
    );
    after(second);
    let (_, mut next) = contribute(
        &owner,
        &f,
        &active,
        "second",
        if shared { start } else { first },
        end,
    );
    assert_eq!(
        choose(&owner, json!({}))["items"][0]["credentialGeneration"],
        "5"
    );
    if shared {
        next["reportId"] = previous["reportId"].clone();
        next["revision"] = json!(2);
        next["usedNano"] = json!("14");
        next["remainingNano"] = json!("86");
    }
    let d = Data {
        f,
        owner,
        run,
        scope,
        previous,
        next,
        _folder: folder,
    };
    d.pair();
    after(reset);
    assert_eq!(status(&d)["settledNano"], "20");
    std::fs::remove_file(idle.join("credential.json")).unwrap();
    (d, reset, idle)
}

fn review(d: &Data, reset: i64, shared: bool) -> Value {
    let mut action = requested(d);
    action["type"] = json!("beginAccountIdleWindows");
    action["includeIdleWindows"] = json!(true);
    action["includeSharedCycles"] = json!(shared);
    action["terms"]["expectedResetAtMs"] = json!(reset);
    let ready = finish(d, op(d, action).unwrap());
    let offer = &ready["boundary"];
    let logins = offer["logins"].as_array().unwrap();
    assert_eq!(ready["includeIdleWindows"], true);
    assert_eq!(logins.len(), 3);
    assert_eq!(offer["receipt"]["idleWindows"], 1);
    assert_eq!(offer["receipt"]["logins"], 3);
    assert_eq!(offer["receipt"]["reports"], if shared { 1 } else { 2 });
    for (index, generation) in ["3", "4", "5"].iter().enumerate() {
        let row = &logins[index];
        assert_eq!(row["credentialGeneration"], *generation);
        assert_eq!(row["active"], index == 2);
        if index == 1 {
            assert_eq!(row["localIdle"], true);
            assert_eq!(row["otherClaims"], 0);
            for key in ["dispatches", "turns", "reports"] {
                assert_eq!(row[key], 0);
            }
            for key in ["firstUseMs", "lastEvidenceMs", "netNano", "coveredNano"] {
                assert_eq!(row.get(key), Some(&Value::Null));
            }
        } else {
            assert!(row.get("localIdle").is_none());
            assert_eq!(row["netNano"], "10");
            assert_eq!(row["coveredNano"], "7");
        }
    }
    for secret in [
        "silent-login",
        "latest-login",
        "verified-a",
        "no-local-claims",
        "credential.",
        "proof_location",
    ] {
        assert!(!offer.to_string().contains(secret));
    }
    let mut choice = fx::approved(d, &ready);
    let decision = &mut choice["subscriptionBoundary"];
    decision["allRotations"] = json!(true);
    decision["includeIdleWindows"] = json!(true);
    decision["rotationConsents"] = Value::Array(logins.iter().map(consent).collect());
    if shared {
        let periods = offer["cycleReviews"].as_array().unwrap();
        assert_eq!(periods.len(), 1);
        let parts = periods[0]["portions"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0]["credentialGeneration"], "3");
        assert_eq!(parts[1]["credentialGeneration"], "5");
        decision["includeSharedCycles"] = json!(true);
        decision["cycleConsents"]=Value::Array(periods.iter().map(|item|
            json!({"confirmed":true,"review":item["review"],"startMs":item["startMs"],"endMs":item["endMs"]})
        ).collect());
    } else {
        assert!(offer.get("cycleReviews").is_none());
    }
    choice
}

#[test]
#[ignore = "Hosted Linux with two actual scheduler switches and isolated signed billing documents"]
fn native_agent_idle_login_renewal_never_infers_a_charge_or_skips_a_missing_proof() {
    for shared in [false, true] {
        let (d, reset, idle) = fixture(shared);
        let mut omitted = review(&d, reset, shared);
        omitted["subscriptionBoundary"]["rotationConsents"][1]
            .as_object_mut()
            .unwrap()
            .remove("localIdle");
        assert!(!d.send("main", "budget.set", omitted).ok);
        let mut reattributed = review(&d, reset, shared);
        reattributed["subscriptionBoundary"]["rotationConsents"][1]["otherClaims"] = json!(1);
        assert!(!d.send("main", "budget.set", reattributed).ok);
        let mut downgraded = review(&d, reset, shared);
        downgraded["subscriptionBoundary"]
            .as_object_mut()
            .unwrap()
            .remove("includeIdleWindows");
        assert!(!d.send("main", "budget.set", downgraded).ok);
        let stale = review(&d, reset, shared);
        let retained = idle.join("credential.proof.json");
        let bytes = std::fs::read(&retained).unwrap();
        std::fs::remove_file(&retained).unwrap();
        assert!(!d.send("main", "budget.set", stale).ok);
        assert_eq!(status(&d)["resetAtMs"], reset);
        assert_eq!(status(&d)["settledNano"], "20");
        write_private_file(&retained, &bytes).unwrap();
        let approval = review(&d, reset, shared);
        let done = d.send("main", "budget.set", approval.clone());
        assert!(done.ok, "{done:?}");
        let receipt = done.result.unwrap();
        assert_eq!(receipt["historicalSettledNano"], "20");
        assert_eq!(receipt["subscriptionRollover"]["idleWindows"], 1);
        assert_eq!(receipt["subscriptionRollover"]["logins"], 3);
        assert_eq!(
            receipt["subscriptionRollover"]["reports"],
            if shared { 1 } else { 2 }
        );
        assert!(!d.send("main", "budget.set", approval).ok);
        assert!(!idle.join("credential.json").exists());
    }
}
