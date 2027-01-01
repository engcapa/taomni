use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof,
    adapters::LivenessState,
    contract::{
        CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    },
    service::OrchestrationService,
    store::now_ms,
};
use ed25519_dalek::{Signer, SigningKey};

struct Fixture(SigningKey);

impl Fixture {
    fn new() -> Self {
        let f = Self(SigningKey::from_bytes(&[71; 32]));
        f.pin(false);
        f
    }
    fn pin(&self, revoked: bool) {
        trust::TEST_ISSUERS.with(|v| {
            *v.borrow_mut() = Some(
                json!([{
                    "issuer":"test","keyId":"test-issuer","provider":"claude-code",
                    "publicKeyHex":hex::encode(self.0.verifying_key().as_bytes()),
                    "minimumGeneration":3,"revoked":revoked,"revokedInstances":["removed"]
                }])
                .to_string(),
            )
        });
    }
    fn identity(&self) -> Value {
        json!({"provider":"claude-code","issuer":"test","keyId":"test-issuer","account":"verified-a","instance":"inst","generation":3,"proofId":"proof-7"})
    }
    fn sign(&self, domain: &[u8], value: &Value) -> String {
        let payload = value.to_string();
        let signature = self.0.sign(&[domain, payload.as_bytes()].concat());
        json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}).to_string()
    }
    fn invoice(&self, dispatch: &str) -> Value {
        json!({"identity":self.identity(),"profileGeneration":"generation-a","dispatchId":dispatch,"reservationTurnId":"turn-1",
            "nativeSession":"session","nativeTurn":"native","receiptId":"receipt-a","revision":1,
            "cycleStartMs":100,"cycleEndMs":200,"meteredAtMs":105,"issuedAtMs":108,"currency":"USD",
            "grossNano":"25","discountNano":"8","totalNano":"17"})
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        trust::TEST_ISSUERS.with(|v| *v.borrow_mut() = None);
    }
}

const SCOPE: &str = "source:claude-code";
fn seeded(s: &mut OrchestrationStore, f: &Fixture, bound: bool) -> (String, i64) {
    seed_session(s, f, bound, "session", false)
}

fn seed_session(
    s: &mut OrchestrationStore,
    f: &Fixture,
    bound: bool,
    session: &str,
    two_turns: bool,
) -> (String, i64) {
    seed_with_policy(s, f, bound, session, two_turns, |_, _| {})
}

fn seed_with_policy(
    s: &mut OrchestrationStore,
    f: &Fixture,
    bound: bool,
    session: &str,
    two_turns: bool,
    configure: impl FnOnce(&mut OrchestrationStore, &str),
) -> (String, i64) {
    seed_with_limit(s, f, bound, session, two_turns, 100, configure)
}

fn seed_with_limit(
    s: &mut OrchestrationStore,
    f: &Fixture,
    bound: bool,
    session: &str,
    two_turns: bool,
    limit: u128,
    configure: impl FnOnce(&mut OrchestrationStore, &str),
) -> (String, i64) {
    let (run, _) = s
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "project".into(),
                base_ref: "main".into(),
                objective: "fixture".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            100,
        )
        .unwrap();
    s.set_budget_policy(SCOPE, limit, Some(200), 101).unwrap();
    configure(s, &run);
    s.create_task(
        &CreateTaskParams {
            run_id: run,
            title: "fixture".into(),
            agent_id: "Claude Code".into(),
            parent_task_id: None,
            depends_on: vec![],
            spec: json!({"estimatedTurnNano":"20","turnMode":"strict","accountScope":"verified-a"}),
            requested_scope: vec!["worktree:read".into()],
            branch: None,
        },
        102,
    )
    .unwrap();
    let claim = s.claim_next(103).unwrap().unwrap();
    let id = claim.dispatch_id;
    s.mark_dispatch_active(&id, 104).unwrap();
    let identity: Identity = serde_json::from_value(f.identity()).unwrap();
    if bound {
        s.bind_billing_identity(&id, "claude-code", session, Some(&identity), 104)
            .unwrap();
    }
    s.conn.execute(
        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
         VALUES('sess-'||?1,?1,'claude-code','fixture','verified-a',?2,'worktree',104)",params![id,session]).unwrap();
    if !bound {
        assert!(
            s.bind_billing_identity(&id, "claude-code", session, Some(&identity), 105)
                .is_err()
        );
    }
    s.record_reservation_request_link(
        &id,
        "turn-1",
        Some("turn-1"),
        Some("native"),
        Some("request"),
        104,
    )
    .unwrap();
    if two_turns {
        s.reserve_budget_turn(SCOPE, &id, "turn-2", Some(20), true, 104)
            .unwrap();
        s.record_reservation_request_link(
            &id,
            "turn-2",
            Some("turn-2"),
            Some("native-two"),
            Some("request-two"),
            104,
        )
        .unwrap();
    }
    s.fence_stopped_actor(&id, Some(claim.epoch), &exit(false), 105)
        .unwrap();
    (id, claim.epoch)
}
fn exit(confirmed: bool) -> ProcessExitProof {
    ProcessExitProof {
        pid: Some(123),
        confirmed_exited: confirmed,
        exit_code: confirmed.then_some(0),
        liveness: if confirmed {
            LivenessState::ExitedReclaimed
        } else {
            LivenessState::Unverifiable
        },
    }
}

#[test]
fn r55_unattested_labels_and_wrong_account_or_turn_never_settle() {
    let f = Fixture::new();
    let actor = AuthenticatedPrincipal::desktop_human("main", 110);
    for bound in [false, true] {
        let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
        let (id, epoch) = seeded(&mut s, &f, bound);
        s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
            .unwrap();
        let bill = f.invoice(&id);
        let submit = |s: &mut OrchestrationStore, b: &Value| {
            s.import_statement(
                &actor,
                &json!({"statement":f.sign(trust::INVOICE_DOMAIN,b)}),
                false,
                110,
            )
        };
        if !bound {
            assert!(submit(&mut s, &bill).is_err());
        }
        for (key, value) in [
            ("profileGeneration", json!("old")),
            ("nativeTurn", json!("other")),
            ("nativeSession", json!("other")),
            ("totalNano", json!("1")),
            ("currency", json!("EUR")),
            ("meteredAtMs", json!(200)),
            ("issuedAtMs", json!(111)),
            ("revision", json!(0)),
        ] {
            let mut bad = bill.clone();
            bad[key] = value;
            assert!(submit(&mut s, &bad).is_err(), "{key}");
        }
        for (key, value) in [
            ("account", json!("spoof")),
            ("instance", json!("removed")),
            ("generation", json!(2)),
            ("proofId", json!("new-proof")),
        ] {
            let mut bad = bill.clone();
            bad["identity"][key] = value;
            assert!(submit(&mut s, &bad).is_err(), "{key}");
        }
        assert_eq!(s.query_budget_status(SCOPE).unwrap().unknown_nano, "20");
        assert_eq!(
            s.conn
                .query_row("SELECT COUNT(*) FROM billing_turn_statements", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn r55_signed_wire_final_total_preserves_exit_hold_revisions_and_revocation() {
    let f = Fixture::new();
    let svc = OrchestrationService::open_in_memory("generation-a").unwrap();
    let (id, epoch) = svc.with_store(|s| Ok(seeded(s, &f, true))).unwrap();
    let mut bill = f.invoice(&id);
    let send = |window: &str, request_id: &str, raw: String| {
        svc.execute(
            &AuthenticatedPrincipal::desktop_human(window, now_ms()),
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: request_id.into(),
                command: "usage.billing_import".into(),
                params: json!({"statement":raw}),
            },
        )
    };
    let original = f.sign(trust::INVOICE_DOMAIN, &bill);
    assert!(!send("other", "detached", original.clone()).ok);
    assert!(
        !send(
            "main",
            "wrong-domain",
            f.sign(trust::IDENTITY_DOMAIN, &bill)
        )
        .ok
    );
    assert!(
        !send(
            "main",
            "modified",
            original.replace("verified-a", "verified-b")
        )
        .ok
    );
    let accepted = send("main", "valid", original.clone());
    assert!(accepted.ok, "{accepted:?}");
    assert_eq!(accepted.result.unwrap()["held"], true);
    svc.commit(|s| {
        s.fence_stopped_actor(&id, Some(epoch), &exit(true), 115)
            .map(|_| ())
    })
    .unwrap();
    let updated = send("main", "valid", original.clone());
    assert_eq!(updated.result.unwrap()["held"], false);
    let status = || {
        svc.with_store(|s| Ok(s.query_budget_status(SCOPE).unwrap()))
            .unwrap()
    };
    assert_eq!(status().settled_nano, "17");
    bill["totalNano"] = json!("21");
    bill["discountNano"] = json!("4");
    assert!(!send("main", "substitute", f.sign(trust::INVOICE_DOMAIN, &bill)).ok);
    bill["revision"] = json!(2);
    let correction = f.sign(trust::INVOICE_DOMAIN, &bill);
    assert!(send("main", "new", correction.clone()).ok);
    assert!(!send("main", "valid", original).ok);
    assert_eq!(status().settled_nano, "21");
    f.pin(true);
    assert!(!send("main", "new", correction).ok);
    svc.commit(|s| s.reconcile_dispatch_budgets_from_ledger(&id, 120))
        .unwrap();
    assert_eq!(status().unknown_nano, "21");
}

#[cfg(target_os = "linux")]
#[test]
fn r55_credential_certificate_binds_seed_and_expires_on_resume() {
    use crate::orchestration::{
        billing_identity::verify_seed,
        provider_private::{ensure_private_directory, write_private_file},
    };
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("billing");
    ensure_private_directory(&root).unwrap();
    let seed = root.join("credential.json");
    let bytes = b"synthetic-provider-fixture";
    let cert = json!({"identity":f.identity(),"credentialSha256":hex::encode(Sha256::digest(bytes)),
        "validFromMs":100,"validUntilMs":200});
    assert!(
        verify_seed(&seed, "claude-code", bytes, 100)
            .unwrap()
            .is_none()
    );
    write_private_file(
        &root.join("credential.proof.json"),
        f.sign(trust::IDENTITY_DOMAIN, &cert).as_bytes(),
    )
    .unwrap();
    assert!(
        verify_seed(&seed, "claude-code", bytes, 100)
            .unwrap()
            .is_some()
    );
    assert!(verify_seed(&seed, "codex", bytes, 110).is_err());
    assert!(verify_seed(&seed, "claude-code", b"rotated", 110).is_err());
    assert!(verify_seed(&seed, "claude-code", bytes, 200).is_err());
    f.pin(true);
    assert!(verify_seed(&seed, "claude-code", bytes, 110).is_err());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn r61_managed_claim_binds_real_seed_before_reserving_and_refuses_rotation() {
    use crate::orchestration::{
        automation_rt::{TriggerFireOutcome, TriggerRegistration},
        billing_admission as gate,
        provider_private::{ensure_private_directory, write_private_file},
    };
    use sha2::{Digest, Sha256};
    let f = Fixture::new();
    for rotated in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().canonicalize().unwrap();
        let root = profile.join("provider-login");
        let folder = root.join("claude-code");
        ensure_private_directory(&root).unwrap();
        ensure_private_directory(&folder).unwrap();
        let bytes = b"fixture-only";
        write_private_file(&folder.join("credential.json"), bytes).unwrap();
        let pin = |value: Value| {
            let cert = json!({"identity":value,"credentialSha256":hex::encode(Sha256::digest(bytes)),
                "validFromMs":90,"validUntilMs":200});
            write_private_file(
                &folder.join("credential.proof.json"),
                f.sign(trust::IDENTITY_DOMAIN, &cert).as_bytes(),
            )
            .unwrap();
        };
        pin(f.identity());
        let mut s = OrchestrationStore::open(&profile.join("orchestration.db"), "managed").unwrap();
        let reg = TriggerRegistration {
            id: "review".into(),
            kind: "cron".into(),
            owner: "human".into(),
            project_id: "repo".into(),
            timezone: "UTC".into(),
            schedule: "* * * * *".into(),
            template_objective: "Review".into(),
            lead_agent: "Claude Code".into(),
            base_ref: "main".into(),
            required_credential_key: None,
        };
        s.register_automation_trigger(&reg, 100).unwrap();
        s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano','10','$.turnMode','strict')",[]).unwrap();
        let composite = "acct:other|src:claude-code|env:local|run:*|reset:none";
        for (scope, limit) in [
            ("trigger:review", 100),
            ("account:verified-a", 50),
            ("account:other", 1),
            (composite, 1),
            ("account:*", 100),
        ] {
            s.set_budget_policy(scope, limit, None, 101).unwrap();
        }
        assert!(
            s.automation_budget_available(
                "trigger:review",
                "trigger:review",
                "Claude Code",
                10,
                102
            )
            .unwrap()
        );
        assert!(matches!(
            s.fire_cron_trigger("review", 1, false, true, true, 103)
                .unwrap(),
            TriggerFireOutcome::CreatedRun { .. }
        ));
        let mut switched = f.identity();
        switched["instance"] = json!("new-instance");
        if rotated {
            pin(switched.clone());
            assert!(
                !s.automation_budget_available(
                    "trigger:review",
                    "trigger:review",
                    "Claude Code",
                    10,
                    104
                )
                .unwrap()
            );
        }
        let claimed = s.atomic(|s| gate::claim(s, true, 105)).unwrap();
        if rotated {
            assert!(claimed.is_none());
            assert_eq!(
                s.query_budget_status("trigger:review")
                    .unwrap()
                    .reserved_nano,
                "0"
            );
            continue;
        }
        let (claim, binding) = claimed.unwrap();
        let id = &claim.dispatch_id;
        for scope in ["trigger:review", "account:verified-a", "account:*"] {
            assert_eq!(
                s.query_budget_status(scope).unwrap().reserved_nano,
                "10",
                "{scope}"
            );
        }
        for scope in ["account:other", composite] {
            assert_eq!(
                s.query_budget_status(scope).unwrap().reserved_nano,
                "0",
                "{scope}"
            );
        }
        let original: Identity = serde_json::from_value(f.identity()).unwrap();
        let other: Identity = serde_json::from_value(switched).unwrap();
        gate::launch(binding, async {
            assert!(gate::attested_launch(id));
            gate::verify_launch(id, Some(&original)).unwrap();
            assert!(gate::verify_launch(id, Some(&other)).is_err());
            assert!(gate::verify_launch(id, None).is_err());
            assert!(gate::verify_launch("other", Some(&original)).is_err());
        })
        .await;
        assert!(
            s.bind_billing_identity(id, "claude-code", "session", Some(&other), 106)
                .is_err()
        );
        s.bind_billing_identity(id, "claude-code", "session", Some(&original), 106)
            .unwrap();
        assert!(
            s.conn
                .execute("UPDATE dispatch_billing_pins SET identity_json='{}'", [])
                .is_err()
        );
    }
}

#[test]
fn r61_revoked_settled_statement_without_usage_returns_to_unknown_on_full_reconciliation() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, epoch) = seeded(&mut s, &f, true);
    s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
        .unwrap();
    let invoice = f.sign(trust::INVOICE_DOMAIN, &f.invoice(&id));
    s.import_statement(
        &AuthenticatedPrincipal::desktop_human("main", 110),
        &json!({"statement":invoice}),
        false,
        110,
    )
    .unwrap();
    s.conn
        .execute(
            "UPDATE dispatches SET state='settled',settled_at=111,slot_held=0 WHERE id=?1",
            [&id],
        )
        .unwrap();
    assert_eq!(s.query_budget_status(SCOPE).unwrap().settled_nano, "17");
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM usage_records", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    f.pin(true);
    s.reconcile_all_settled_dispatch_budgets(112).unwrap();
    let status = s.query_budget_status(SCOPE).unwrap();
    assert_eq!(status.settled_nano, "0");
    assert!(status.unknown_nano.parse::<u128>().unwrap() >= 17);
}

#[test]
fn r74_new_reservation_respects_instance_generation_without_reassigning_old_bills() {
    let f = Fixture::new();
    let mut store = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (dispatch, _) = seeded(&mut store, &f, true);
    let original: Identity = serde_json::from_value(f.identity()).unwrap();
    let pin = |identity: &Identity, epoch: i64| {
        store.conn.execute(
            "INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
             VALUES(?1,?2,'generation-a',?3,103)",
            params![dispatch,epoch,serde_json::to_string(identity).unwrap()]).unwrap();
    };
    pin(&original, 1);
    store.check_login_generation(&original).unwrap();
    let mut renewed = original.clone();
    renewed.proof_id = "renewal".into();
    assert!(store.check_login_generation(&renewed).is_err());
    renewed.generation += 1;
    store.check_login_generation(&renewed).unwrap();
    let mut other = renewed.clone();
    other.account = "different".into();
    assert!(store.check_login_generation(&other).is_err());
    other.instance = "separate".into();
    store.check_login_generation(&other).unwrap();
    pin(&renewed, 2);
    assert!(store.check_login_generation(&original).is_err());
    store.check_login_generation(&renewed).unwrap();
    let stored: String = store
        .conn
        .query_row(
            "SELECT identity_json FROM billing_identities WHERE dispatch_id=?1",
            [dispatch],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(serde_json::from_str::<Identity>(&stored).unwrap(), original);
}

#[path = "billing_entitlement_tests.rs"]
mod entitlement_tests;

#[path = "billing_currency_tests.rs"]
mod currency_tests;

#[cfg(target_os = "linux")]
#[test]
fn r87_session_binding_rechecks_private_dispatch_copy_and_provisioned_seed() {
    use crate::orchestration::{
        provider_home::{HomeContext, current_billing_identity, prepare},
        provider_private::{ensure_private_directory, write_private_file},
    };
    use sha2::{Digest, Sha256};
    let fixture = Fixture::new();
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path();
    let root = profile.join("provider-login");
    let login = root.join("claude-code");
    ensure_private_directory(&root).unwrap();
    ensure_private_directory(&login).unwrap();
    let bytes = b"test-credential";
    let proof = json!({
        "identity":fixture.identity(),
        "credentialSha256":hex::encode(Sha256::digest(bytes)),
        "validFromMs":0, "validUntilMs":i64::MAX,
    });
    write_private_file(&login.join("credential.json"), bytes).unwrap();
    write_private_file(
        &login.join("credential.proof.json"),
        fixture.sign(trust::IDENTITY_DOMAIN, &proof).as_bytes(),
    )
    .unwrap();
    let program = std::env::current_exe().unwrap();
    let home = prepare(&HomeContext {
        profile,
        dispatch: "one",
        generation: "generation-a",
        provider: "claude-code",
        program: &program,
        worktree: profile,
        read_only: true,
        network: false,
        resume: false,
    })
    .unwrap();
    let check =
        || current_billing_identity(profile, "one", "claude-code", "generation-a", now_ms());
    assert!(check().unwrap().is_some());
    let mounted = home.join(".claude/.credentials.json");
    write_private_file(&mounted, b"changed-account").unwrap();
    assert!(check().is_err());
    write_private_file(&mounted, bytes).unwrap();
    assert!(check().unwrap().is_some());
    std::fs::remove_file(&mounted).unwrap();
    std::os::unix::fs::symlink(login.join("credential.json"), mounted).unwrap();
    assert!(check().is_err());
}

#[cfg(target_os = "linux")]
#[path = "provider_account_tests.rs"]
mod provider_account_tests;

#[path = "billing_ceiling_tests.rs"]
mod billing_ceiling_tests;

#[path = "billing_batch_tests.rs"]
mod billing_batch_tests;

#[path = "usage_attribution_tests.rs"]
mod usage_attribution_tests;
