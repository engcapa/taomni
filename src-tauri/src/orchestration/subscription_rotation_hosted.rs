//! Hosted Linux only. Exercise two private signed slots, the actual
//! scheduling and admitted claim path, proof replacement and settlement.
//! Keys, provider responses and exit observations are disposable fixtures.
use super::*;
use crate::orchestration::{
    billing_admission, provider_accounts,
    provider_private::{ensure_private_directory, write_private_file},
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const PROVIDER: &str = "claude-code";

fn install(
    root: &Path,
    f: &Fixture,
    identity: &Value,
    slot: Option<&str>,
    seed: &[u8],
    from: i64,
    until: i64,
) -> PathBuf {
    let mut dir = root.to_path_buf();
    for name in ["provider-login", PROVIDER]
        .into_iter()
        .chain(slot.into_iter().flat_map(|s| ["accounts", s]))
    {
        dir.push(name);
        ensure_private_directory(&dir).unwrap();
    }
    let payload = json!({"identity":identity,"credentialSha256":hex::encode(Sha256::digest(seed)),
        "validFromMs":from,"validUntilMs":until});
    let signature = f.sign(trust::IDENTITY_DOMAIN, &payload);
    write_private_file(&dir.join("credential.json"), seed).unwrap();
    write_private_file(&dir.join("credential.proof.json"), signature.as_bytes()).unwrap();
    dir
}

fn choose(owner: &OrchestrationService, extra: Value) -> Value {
    let mut fields = json!({"provider":PROVIDER,"generation":"generation-a"});
    fields
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    provider_accounts::execute(
        owner,
        "main",
        owner.vault_epoch(),
        serde_json::from_value(fields).unwrap(),
    )
    .unwrap()
}

fn contribute(
    owner: &OrchestrationService,
    f: &Fixture,
    identity: &Value,
    project: &str,
    from: i64,
    until: i64,
) -> (String, Value) {
    let id: Identity = serde_json::from_value(identity.clone()).unwrap();
    let at = now_ms();
    let session = format!("session-{project}");
    let native = format!("native-{project}");
    let request = format!("request-{project}");
    let (run, dispatch) = owner
        .commit(|s| {
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: project.into(),
                    base_ref: "main".into(),
                    objective: "isolated slot".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                at,
            )?;
            s.create_task(&CreateTaskParams{
            run_id:run.clone(),title:"metered".into(),agent_id:"Claude Code".into(),
            parent_task_id:None,depends_on:vec![],branch:None,
            requested_scope:vec!["worktree:read".into()],
            spec:json!({"estimatedTurnNano":"20","turnMode":"strict","accountScope":"verified-a"}),
        },at)?;
            let (claim, pin) = billing_admission::claim(s, true, at)?.unwrap();
            assert!(pin.is_some());
            assert_eq!(claim.run_id, run);
            let dispatch = claim.dispatch_id;
            s.mark_dispatch_active(&dispatch, at)?;
            s.bind_billing_identity(&dispatch, PROVIDER, &session, Some(&id), at)?;
            s.conn
                .execute(
                    "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
            native_session_ref,workspace_identity,updated_at)
            VALUES('session-'||?1,?1,'claude-code','fixture','verified-a',?2,'worktree',?3)",
                    params![dispatch, session, at],
                )
                .unwrap();
            s.record_reservation_request_link(
                &dispatch,
                "turn-1",
                Some("turn-1"),
                Some(&native),
                Some(&request),
                at,
            )?;
            s.fence_stopped_actor(&dispatch, Some(claim.epoch), &exit(false), at)?;
            s.fence_stopped_actor(&dispatch, Some(claim.epoch), &exit(true), at)?;
            Ok((run, dispatch))
        })
        .unwrap();
    let mut bill = f.invoice(&dispatch);
    bill["identity"] = identity.clone();
    bill["nativeSession"] = json!(session);
    bill["nativeTurn"] = json!(native);
    bill["receiptId"] = json!(format!("invoice-{project}"));
    bill["cycleStartMs"] = json!(from);
    bill["cycleEndMs"] = json!(until);
    bill["meteredAtMs"] = json!(at);
    bill["issuedAtMs"] = json!(at);
    bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
    bill["totalNano"] = json!("10");
    owner
        .commit(|s| {
            s.import_statement(
                &AuthenticatedPrincipal::desktop_human("main", at),
                &json!({"statement":f.sign(trust::INVOICE_DOMAIN,&bill)}),
                false,
                at,
            )?;
            Ok(())
        })
        .unwrap();
    let mut balance = report(f, &dispatch);
    balance["identity"] = identity.clone();
    balance["reportId"] = json!(format!("plan-{project}"));
    balance["cycleStartMs"] = json!(from);
    balance["cycleEndMs"] = json!(until);
    balance["observedAtMs"] = json!(at);
    balance["issuedAtMs"] = json!(at);
    balance["usedNano"] = json!("7");
    balance["remainingNano"] = json!("93");
    (run, balance)
}

fn after(at: i64) {
    if let Ok(wait) = u64::try_from(at + 10 - now_ms()) {
        assert!(wait < 30_000);
        std::thread::sleep(std::time::Duration::from_millis(wait));
    }
    assert!(now_ms() >= at);
}

fn consent(item: &Value) -> Value {
    let mut approval = json!({"confirmed":true,"review":item["review"],"credentialGeneration":item["credentialGeneration"]});
    if item["localIdle"] == true {
        approval["localIdle"] = json!(true);
        approval["otherClaims"] = item["otherClaims"].clone();
    }
    if let Some(start) = item.get("approvedStartMs") {
        approval["approvedStartMs"] = start.clone();
    }
    if let Some(series) = item.get("seriesApproval") {
        approval["seriesApproval"] = series.clone();
    }
    approval
}

fn decide(d: &Data, reset: i64) -> Value {
    let mut start = requested(d);
    start["terms"]["expectedResetAtMs"] = json!(reset);
    let ready = finish(d, op(d, start).unwrap());
    let offer = &ready["boundary"];
    let logins = offer["logins"].as_array().unwrap();
    assert_eq!(logins.len(), 2);
    assert_eq!(logins[0]["credentialGeneration"], "3");
    assert_eq!(logins[0]["active"], false);
    assert_eq!(logins[1]["credentialGeneration"], "4");
    assert_eq!(logins[1]["active"], true);
    assert_eq!(logins[1]["turns"], 1);
    assert_eq!(logins[0]["reports"], 1);
    assert_eq!(logins[1]["coveredNano"], "7");
    assert_eq!(logins[0]["netNano"], "10");
    assert_eq!(offer["receipt"]["logins"], 2);
    for value in [
        "next-login",
        "private-old",
        "private-new",
        "proof-7",
        "second-proof",
        "verified-a",
        "credential.json",
    ] {
        assert!(!offer.to_string().contains(value), "{value}");
    }
    let mut approval = fx::approved(d, &ready);
    approval["subscriptionBoundary"]["allRotations"] = json!(true);
    approval["subscriptionBoundary"]["rotationConsents"] =
        Value::Array(logins.iter().map(consent).collect());
    approval
}

#[path = "subscription_idle_hosted.rs"]
mod idle;

#[path = "subscription_shared_hosted.rs"]
mod shared;

fn rotation_fixture(shared: bool) -> (Data, i64, PathBuf, PathBuf) {
    rotation_case(shared, false)
}

fn rotation_case(shared: bool, deferred: bool) -> (Data, i64, PathBuf, PathBuf) {
    series_case(shared, deferred, false)
}

fn series_case(shared: bool, deferred: bool, continuing: bool) -> (Data, i64, PathBuf, PathBuf) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let f = Fixture::new();
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let old = f.identity();
    let mut next = old.clone();
    next["generation"] = json!(4);
    next["proofId"] = json!("second-proof");
    let start = now_ms() - 60_000;
    let deadline = now_ms() + 10_000;
    let reset = deadline + 8_000;
    let end = deadline + 600_000;
    let original = install(&profile, &f, &old, None, b"private-old", 0, deadline);
    let live = install(
        &profile,
        &f,
        &next,
        Some("next-login"),
        b"private-new",
        if deferred { deadline } else { 0 },
        end + 60_000,
    );
    if continuing {
        let mut third = old.clone();
        third["generation"] = json!(5);
        third["proofId"] = json!("last-proof");
        install(
            &profile,
            &f,
            &third,
            Some("future-login"),
            b"private-future",
            end + 60_000,
            end + 1_000_000,
        );
    }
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
        if shared { end } else { deadline },
    );
    let initial = choose(&owner, json!({}));
    let action = if continuing {
        assert_eq!(initial["windowSeries"].as_array().unwrap().len(), 2);
        json!({"kind":"scheduleSeries","windows":initial["windowSeries"]})
    } else if deferred {
        let window = &initial["nextWindows"][0];
        assert_eq!(window["startsAtMs"], deadline);
        assert_eq!(window["expiresAtMs"], end + 60_000);
        json!({"kind":"scheduleNext","slotRef":window["slotRef"],
            "startsAtMs":window["startsAtMs"],"expiresAtMs":window["expiresAtMs"]})
    } else {
        assert_eq!(initial["items"][1]["rotateAtMs"], deadline);
        json!({"kind":"schedule","slotRef":initial["items"][1]["slotRef"]})
    };
    let scheduled = choose(
        &owner,
        json!({"rotate":{"confirmed":true,"review":initial["review"],"action":action}}),
    );
    assert_eq!(scheduled["rotationReceipt"]["atMs"], deadline);
    after(deadline);
    let (_, mut next) = contribute(
        &owner,
        &f,
        &next,
        "second",
        if shared { start } else { deadline },
        end,
    );
    if shared {
        next["reportId"] = previous["reportId"].clone();
        next["revision"] = json!(2);
        next["usedNano"] = json!("14");
        next["remainingNano"] = json!("86");
    }
    assert_eq!(
        choose(&owner, json!({}))["items"][0]["credentialGeneration"],
        "4"
    );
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
    (d, reset, original, live)
}

#[test]
#[ignore = "Hosted Linux with private signed credential documents and a real scheduler transition"]
fn native_agent_cross_project_login_rotation_rechecks_the_original_private_documents() {
    let (d, reset, original, live) = rotation_fixture(false);
    let profile = d.owner.data_dir().unwrap();
    // The retired secret may be gone. The independently signed proof is
    // still required and replacing even identical bytes revokes this ticket.
    std::fs::remove_file(original.join("credential.json")).unwrap();
    let first = decide(&d, reset);
    let proof = original.join("credential.proof.json");
    let bytes = std::fs::read(&proof).unwrap();
    write_private_file(&proof, &bytes).unwrap();
    assert!(!d.send("main", "budget.set", first).ok);
    let second = decide(&d, reset);
    let current = live.join("credential.json");
    write_private_file(&current, b"wrong").unwrap();
    assert!(!d.send("main", "budget.set", second).ok);
    write_private_file(&current, b"private-new").unwrap();
    let mut missing = decide(&d, reset);
    missing["subscriptionBoundary"]["rotationConsents"][0]["confirmed"] = json!(false);
    assert!(!d.send("main", "budget.set", missing).ok);
    assert_eq!(status(&d)["resetAtMs"], reset);
    let snapshot = profile.join("reviewed-backup.db");
    d.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&snapshot)
        .unwrap();
    let copy = OrchestrationStore::open(&snapshot, "generation-a").unwrap();
    let count: i64 = copy
        .conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'provider.rotation.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    drop(copy);
    let approved = decide(&d, reset);
    let result = d.send("main", "budget.set", approved.clone());
    assert!(result.ok, "{result:?}");
    let receipt = result.result.unwrap();
    assert_eq!(receipt["subscriptionRollover"]["logins"], 2);
    assert_eq!(receipt["subscriptionRollover"]["projects"], 2);
    assert_eq!(receipt["closedPeriods"][0]["previousResetAtMs"], reset);
    assert!(!d.send("main", "budget.set", approved).ok);
    let raw:String=d.owner.store_guard().unwrap().conn.query_row("SELECT result FROM audit_log WHERE policy='billing.subscription.account-project-rotations.v1'
       AND decision='confirmed' AND actor='desktop:main'",[],|r|r.get(0)).unwrap();
    let audit: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(audit["loginReviews"].as_array().unwrap().len(), 2);
    assert_eq!(audit["receipt"], receipt["subscriptionRollover"]);
    for key in [
        "private-old",
        "private-new",
        "second-proof",
        "verified-a",
        "next-login",
    ] {
        assert!(!raw.contains(key));
    }
}

#[test]
#[ignore = "Hosted Linux with actual time, private credentials and a persistent profile restart"]
fn native_agent_approved_series_continues_after_reopen_without_changing_past_logins() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let f = Fixture::new();
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let old = f.identity();
    let mut b = old.clone();
    b["generation"] = json!(4);
    b["proofId"] = json!("replacement-4");
    let mut c = old.clone();
    c["generation"] = json!(5);
    c["proofId"] = json!("replacement-5");
    let start = now_ms() + 10_000;
    let second = start + 12_000;
    install(&profile, &f, &old, None, b"one", 0, start);
    install(&profile, &f, &b, Some("future-b"), b"two", start, second);
    install(
        &profile,
        &f,
        &c,
        Some("future-c"),
        b"three",
        second,
        second + 600_000,
    );
    let before = choose(&owner, json!({}));
    let windows = &before["windowSeries"];
    assert_eq!(windows.as_array().unwrap().len(), 2);
    let booked = choose(
        &owner,
        json!({"rotate":{"confirmed":true,"review":before["review"],
        "action":{"kind":"scheduleSeries","windows":windows}}}),
    );
    let reviewed = &booked["rotation"]["series"];
    assert_eq!(reviewed["windows"], *windows);
    assert_eq!(reviewed["verified"], true);
    assert_eq!(booked["items"][0]["credentialGeneration"], "3");
    after(start);
    owner
        .commit(|s| billing_admission::claim(s, true, now_ms()).map(drop))
        .unwrap();
    drop(owner);
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let middle = choose(&owner, json!({}));
    assert_eq!(middle["items"][0]["credentialGeneration"], "4");
    let plan = &middle["rotation"]["series"];
    assert_eq!(plan["verified"], true);
    assert_eq!(plan["windows"], json!([windows[1]]));
    assert_eq!(plan["approvedAtMs"], reviewed["approvedAtMs"]);
    after(second);
    owner
        .commit(|s| billing_admission::claim(s, true, now_ms()).map(drop))
        .unwrap();
    let end = choose(&owner, json!({}));
    assert!(end["rotation"].is_null());
    assert_eq!(end["items"][0]["credentialGeneration"], "5");
    let s = owner.store_guard().unwrap();
    let seq:String=s.conn.query_row("SELECT group_concat(event_type,',') FROM
       (SELECT event_type FROM events WHERE entity_id=?1 AND event_type LIKE 'provider.rotation_%' ORDER BY seq)",
      [PROVIDER],|r|r.get(0)).unwrap();
    assert_eq!(
        seq,
        "provider.rotation_scheduled,provider.rotation_applied,provider.rotation_scheduled,provider.rotation_applied"
    );
}
