use super::*;
use crate::orchestration::{
    billing_admission as gate,
    provider_accounts::{self as accounts, COMMAND},
    provider_home::{HomeContext, current_billing_identity, prepare},
    provider_private::{ensure_private_directory, write_private_file},
};
use sha2::{Digest, Sha256};
use std::path::Path;

const PROVIDER: &str = "claude-code";

fn provision(profile: &Path, fixture: &Fixture, slot: Option<&str>, identity: Value, bytes: &[u8]) {
    let mut folder = profile.to_path_buf();
    for name in ["provider-login", PROVIDER]
        .into_iter()
        .chain(slot.into_iter().flat_map(|s| ["accounts", s]))
    {
        folder.push(name);
        ensure_private_directory(&folder).unwrap();
    }
    let cert = json!({"identity":identity,"credentialSha256":hex::encode(Sha256::digest(bytes)),
        "validFromMs":0,"validUntilMs":i64::MAX});
    write_private_file(&folder.join("credential.json"), bytes).unwrap();
    write_private_file(
        &folder.join("credential.proof.json"),
        fixture.sign(trust::IDENTITY_DOMAIN, &cert).as_bytes(),
    )
    .unwrap();
}

fn catalog(svc: &OrchestrationService) -> Value {
    accounts::execute(
        svc,
        "main",
        svc.vault_epoch(),
        serde_json::from_value(json!({"provider":PROVIDER,"generation":"g"})).unwrap(),
    )
    .unwrap()
}

fn choose(status: &Value, index: usize) -> accounts::Request {
    serde_json::from_value(json!({
        "provider":PROVIDER,"generation":"g","activate":{
            "review":status["review"],"slotRef":status["items"][index]["slotRef"],"confirmed":true
        }
    }))
    .unwrap()
}

fn second(f: &Fixture) -> Value {
    let mut identity = f.identity();
    identity["account"] = json!("account-two");
    identity["instance"] = json!("instance-two");
    identity["proofId"] = json!("proof-two");
    identity
}

#[tokio::test]
async fn r96_account_selection_pins_new_claims_and_retains_old_dispatch_home() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let f = Fixture::new();
    provision(root, &f, None, f.identity(), b"first-fixture");
    provision(
        root,
        &f,
        Some("private-location"),
        second(&f),
        b"second-fixture",
    );
    let svc = OrchestrationService::open_persistent(root, "g").unwrap();
    let info = catalog(&svc);
    assert_eq!(info["items"].as_array().unwrap().len(), 2);
    assert_eq!(info["items"][0]["active"], true);
    for secret in [
        "account-two",
        "proof-two",
        "private-location",
        "second-fixture",
        "provider-login",
    ] {
        assert!(!info.to_string().contains(secret));
    }
    let epoch = svc.vault_epoch();
    assert!(accounts::execute(&svc, "detached", epoch, choose(&info, 1)).is_err());
    assert!(accounts::execute(&svc, "main", epoch, choose(&info, 0)).is_err());
    let after = accounts::execute(&svc, "main", epoch, choose(&info, 1)).unwrap();
    assert_eq!(after["items"][1]["active"], true);
    assert!(accounts::execute(&svc, "main", epoch, choose(&info, 1)).is_err());
    let (claim,pin)=svc.commit(|s|{
        let now=now_ms();
        let (run,_)=s.create_run("desktop-human",&CreateRunParams{
            project_id:"p".into(),base_ref:"main".into(),objective:"test".into(),
            lead_agent:"Claude Code".into(),policy_ref:None
        },now)?;
        for scope in ["account:verified-a","account:account-two"]{
            s.set_budget_policy(scope,100,None,now)?;
        }
        s.create_task(&CreateTaskParams{
            run_id:run,title:"task".into(),agent_id:"Claude Code".into(),parent_task_id:None,
            depends_on:vec![],spec:json!({"estimatedTurnNano":"20","turnMode":"strict","accountScope":"verified-a"}),
            requested_scope:vec!["worktree:read".into()],branch:None,
        },now)?;
        let result=gate::claim(s,true,now)?.unwrap();
        assert_eq!(s.query_budget_status("account:verified-a")?.reserved_nano,"0");
        assert_eq!(s.query_budget_status("account:account-two")?.reserved_nano,"20");
        Ok(result)
    }).unwrap();
    let fresh = accounts::execute(&svc, "main", epoch, choose(&after, 0)).unwrap();
    assert_eq!(fresh["items"][0]["active"], true);
    let id = &claim.dispatch_id;
    let program = std::env::current_exe().unwrap();
    let home = gate::launch(pin, async {
        assert_eq!(
            gate::launch_slot(id).unwrap().as_deref(),
            Some("private-location")
        );
        assert!(gate::launch_slot("wrong").is_err());
        assert!(gate::verify_proof(id, Some("substituted")).is_err());
        prepare(&HomeContext {
            profile: root,
            dispatch: id,
            generation: "g",
            provider: PROVIDER,
            program: &program,
            worktree: root,
            read_only: true,
            network: false,
            resume: false,
        })
        .unwrap()
    })
    .await;
    assert_eq!(
        std::fs::read(home.join(".claude/.credentials.json")).unwrap(),
        b"second-fixture"
    );
    let mounted = current_billing_identity(root, id, PROVIDER, "g", now_ms())
        .unwrap()
        .unwrap();
    assert_eq!(mounted.account, "account-two");
    {
        let s = svc.store_guard().unwrap();
        let bound = accounts::login_for(&s, root, PROVIDER, Some(id), now_ms())
            .unwrap()
            .unwrap();
        assert_eq!(bound.identity, mounted);
        assert_eq!(
            accounts::login_for(&s, root, PROVIDER, None, now_ms())
                .unwrap()
                .unwrap()
                .identity
                .account,
            "verified-a"
        );
    }
    std::fs::remove_file(
        root.join("provider-login/claude-code/accounts/private-location/credential.proof.json"),
    )
    .unwrap();
    assert!(
        accounts::login_for(
            &svc.store_guard().unwrap(),
            root,
            PROVIDER,
            Some(id),
            now_ms()
        )
        .is_err()
    );
    assert!(current_billing_identity(root, id, PROVIDER, "g", now_ms()).is_err());
}

#[test]
fn r96_rotated_or_missing_credentials_never_fall_back_and_restores_suspend_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let f = Fixture::new();
    provision(root, &f, None, f.identity(), b"first");
    provision(root, &f, Some("second"), second(&f), b"second");
    let svc = OrchestrationService::open_persistent(root, "g").unwrap();
    let epoch = svc.vault_epoch();
    let initial = catalog(&svc);
    let selected = accounts::execute(&svc, "main", epoch, choose(&initial, 1)).unwrap();
    let mut rotated = second(&f);
    rotated["generation"] = json!(4);
    rotated["proofId"] = json!("updated");
    provision(root, &f, Some("second"), rotated.clone(), b"rotated");
    assert!(accounts::execute(&svc, "main", epoch, choose(&selected, 0)).is_err());
    assert!(
        accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, now_ms()).is_err()
    );
    let review = catalog(&svc);
    assert_eq!(review["requiresSelection"], true);
    let active = accounts::execute(&svc, "main", epoch, choose(&review, 1)).unwrap();
    assert_eq!(active["requiresSelection"], false);
    provision(root, &f, Some("second"), second(&f), b"rollback");
    assert_eq!(catalog(&svc)["unavailable"], 1);
    assert!(
        accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, now_ms()).is_err()
    );
    provision(root, &f, Some("second"), rotated, b"rotated");
    let backup = root.join("snapshot.db");
    svc.store_guard().unwrap().backup_to_path(&backup).unwrap();
    let restored = OrchestrationStore::open(&backup, "g").unwrap();
    assert!(accounts::login_for(&restored, root, PROVIDER, None, now_ms()).is_err());
    assert!(
        accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, now_ms())
            .unwrap()
            .is_some()
    );
    svc.on_vault_locked(now_ms()).unwrap();
    assert!(accounts::execute(&svc, "main", epoch, choose(&active, 0)).is_err());
    svc.on_vault_unlocked();
    assert!(accounts::execute(&svc, "main", epoch, choose(&active, 0)).is_err());
    assert_eq!(catalog(&svc)["items"][1]["active"], true);
    f.pin(true);
    assert_eq!(catalog(&svc)["requiresSelection"], true);
    assert!(
        accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, now_ms()).is_err()
    );
}

#[test]
fn r96_accounts_refuse_unsafe_slots_untrusted_links_and_caller_paths() {
    for name in ["", ".", "..", "a/b", "a:b", "slot with spaces", "~", "a\\b"] {
        assert!(!accounts::valid_slot(name));
    }
    assert!(
        serde_json::from_value::<accounts::Request>(json!({
            "generation":"g","provider":PROVIDER,"path":"other"
        }))
        .is_err()
    );
    let tmp = tempfile::tempdir().unwrap();
    let f = Fixture::new();
    provision(tmp.path(), &f, Some("proper"), second(&f), b"fixture");
    let root = tmp.path().join("provider-login/claude-code/accounts");
    std::os::unix::fs::symlink(root.join("proper"), root.join("link")).unwrap();
    let svc = OrchestrationService::open_persistent(tmp.path(), "g").unwrap();
    let info = catalog(&svc);
    assert_eq!(info["unavailable"], 1);
    assert_eq!(info["items"].as_array().unwrap().len(), 1);
    assert_eq!(info["items"][0]["active"], false);
}

#[test]
fn r96_signed_substitution_with_reused_proof_id_invalidates_consent_and_claims() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let f = Fixture::new();
    provision(root, &f, Some("a"), f.identity(), b"first");
    let svc = OrchestrationService::open_persistent(root, "g").unwrap();
    let initial = catalog(&svc);
    let epoch = svc.vault_epoch();
    provision(root, &f, Some("a"), f.identity(), b"replacement");
    assert!(accounts::execute(&svc, "main", epoch, choose(&initial, 0)).is_err());
    let reviewed = catalog(&svc);
    accounts::execute(&svc, "main", epoch, choose(&reviewed, 0)).unwrap();
    provision(root, &f, Some("a"), f.identity(), b"first");
    let blocked = catalog(&svc);
    assert_eq!(blocked["requiresSelection"], true);
    assert_eq!(blocked["unavailable"], 1);
    assert!(
        accounts::login_for(&svc.store_guard().unwrap(), root, PROVIDER, None, now_ms()).is_err()
    );
}

#[path = "provider_rotation_tests.rs"]
mod rotation;

#[path = "provider_account_evidence_tests.rs"]
mod evidence_tests;

#[tokio::test(flavor = "current_thread")]
async fn r551_signed_codex_responder_requires_the_bound_dispatch_turn_and_unchanged_login() {
    signed_responder("codex", "Codex", ".codex/auth.json").await;
}

#[tokio::test(flavor = "current_thread")]
async fn r561_signed_claude_responder_requires_the_original_issuer_login_and_session() {
    signed_responder("claude-code", "Claude Code", ".claude/.credentials.json").await;
}

async fn signed_responder(provider: &str, agent: &str, credentials: &str) {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().canonicalize().unwrap();
    let f = Fixture::new();
    trust::TEST_ISSUERS.with(|config| {
        let mut values: Value = serde_json::from_str(config.borrow().as_ref().unwrap()).unwrap();
        values[0]["provider"] = json!(provider);
        *config.borrow_mut() = Some(values.to_string());
    });
    let mut identity = f.identity();
    identity["provider"] = json!(provider);
    let mut dir = profile.clone();
    for part in ["provider-login", provider] {
        dir.push(part);
        ensure_private_directory(&dir).unwrap();
    }
    let bytes = b"dedicated-only-test-data";
    let cert = json!({"identity":identity,"credentialSha256":hex::encode(Sha256::digest(bytes)),
        "validFromMs":0,"validUntilMs":i64::MAX});
    write_private_file(&dir.join("credential.json"), bytes).unwrap();
    write_private_file(
        &dir.join("credential.proof.json"),
        f.sign(trust::IDENTITY_DOMAIN, &cert).as_bytes(),
    )
    .unwrap();
    let host = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let now = now_ms();
    let (claim, pin) = host
        .commit(|s| {
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "test".into(),
                    lead_agent: agent.into(),
                    policy_ref: None,
                },
                now,
            )?;
            s.create_task(
                &CreateTaskParams {
                    run_id: run,
                    title: "read".into(),
                    agent_id: agent.into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    branch: None,
                    requested_scope: vec!["worktree:read".into()],
                    spec: json!({"planOnly":false,"approvedBy":"desktop-human","approvedAtMs":now}),
                },
                now,
            )?;
            let (claim, pin) = gate::claim(s, true, now)?.unwrap();
            s.mark_dispatch_active(&claim.dispatch_id, now)?;
            Ok((claim, pin.unwrap()))
        })
        .unwrap();
    let id = &claim.dispatch_id;
    let program = std::env::current_exe().unwrap();
    let home = gate::launch(Some(pin.clone()), async {
        prepare(&HomeContext {
            profile: &profile,
            dispatch: id,
            generation: "g",
            provider,
            program: &program,
            worktree: &profile,
            read_only: true,
            network: false,
            resume: false,
        })
        .unwrap()
    })
    .await;
    let active = current_billing_identity(&profile, id, provider, "g", now)
        .unwrap()
        .unwrap();
    let verify = || {
        host.store_guard().unwrap().verify_resident_login(
            provider,
            id,
            claim.epoch,
            Some(&pin),
            now_ms(),
        )
    };
    assert!(verify().is_err());
    host.commit(|s|{
        s.bind_billing_identity(id,provider,"original",Some(&active),now)?;
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
            workspace_identity,context_generation,submission,foreground_state,liveness,updated_at)
           VALUES('sess-'||?1,?1,?4,'live','default','original','worktree',?2,'accepted','running','live',?3)",
            rusqlite::params![id,claim.epoch,now,provider]).unwrap();
        Ok(())
    }).unwrap();
    verify().unwrap();
    {
        let store = host.store_guard().unwrap();
        assert!(
            store
                .verify_resident_login(provider, id, claim.epoch, None, now)
                .is_err()
        );
        assert!(
            store
                .verify_resident_login(provider, id, claim.epoch + 1, Some(&pin), now)
                .is_err()
        );
        store
            .conn
            .execute("UPDATE sessions SET native_session_ref='replacement'", [])
            .unwrap();
        assert!(
            store
                .verify_resident_login(provider, id, claim.epoch, Some(&pin), now)
                .is_err()
        );
        store
            .conn
            .execute("UPDATE sessions SET native_session_ref='original'", [])
            .unwrap();
    }
    verify().unwrap();
    std::fs::write(home.join(credentials), b"a later login").unwrap();
    assert!(verify().is_err());
    std::fs::write(home.join(credentials), bytes).unwrap();
    verify().unwrap();
    trust::TEST_ISSUERS.with(|config| {
        let mut values: Value = serde_json::from_str(config.borrow().as_ref().unwrap()).unwrap();
        assert_eq!(values[0]["provider"], provider);
        values[0]["revoked"] = json!(true);
        *config.borrow_mut() = Some(values.to_string());
    });
    assert!(verify().is_err());
}
