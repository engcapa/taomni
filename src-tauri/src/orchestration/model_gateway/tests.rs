use super::*;
use crate::orchestration::{
    billing_identity::{IDENTITY_DOMAIN, TEST_ISSUERS},
    contract::{CreateRunParams, PrincipalRole},
    provider_accounts as accounts,
    provider_private::{ensure_private_directory, write_private_file},
    supervisor_actors::write_private_lease_file,
};
use axum::http::{HeaderMap, HeaderValue, Method, Uri};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
const KEY: &str = "disposable-example-credential";
const MODEL: &str = "claude-example-1";
const PROVIDER: &str = "claude-code";

fn document() -> Value {
    json!({"protocol":"taomni.messages.v1","model":MODEL,"maxOutputTokens":256,"maxRequests":2,
        "workerSha256":"a".repeat(64),"cliSha256":"b".repeat(64),"keySha256":contract::digest(KEY.as_bytes())})
}

fn manifest() -> Manifest {
    Manifest::parse(PROVIDER, document().to_string().as_bytes()).unwrap()
}

fn payload() -> Value {
    json!({"model":MODEL,"messages":[{"role":"user","content":[{"type":"text","text":"isolated fixture"}]}],
        "metadata":{"user_id":"remove-me"},"max_tokens":128,"stream":true})
}

fn project(body: &Value, path: &str) -> Result<contract::Projection> {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("application/json"));
    headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer do-not-forward"),
    );
    contract::project(
        &manifest(),
        &Method::POST,
        &path.parse::<Uri>().unwrap(),
        &headers,
        body.to_string().as_bytes(),
    )
}

fn prompt() -> contract::Projection {
    project(&payload(), "/v1/messages?beta=true").unwrap()
}

#[test]
fn r98_projection_rejects_ambient_auth_hosted_tools_and_unapproved_destinations() {
    let valid = prompt();
    assert!(!valid.body.contains("remove-me"));
    assert!(!valid.body.contains("do-not-forward"));
    for path in [
        "/v1/files",
        "/v1/messages?dest=elsewhere",
        "https://example.invalid/v1/messages",
        "/v1/messages/",
    ] {
        assert!(project(&payload(), path).is_err());
    }
    for (name, bad) in [
        ("max_tokens", json!(257)),
        ("max_tokens", json!(0)),
        ("model", json!("claude-other")),
        ("mcp_servers", json!([])),
        (
            "tools",
            json!([{"type":"web_search_20250305","name":"search","input_schema":{}}]),
        ),
        (
            "messages",
            json!([{"role":"user","content":[{"type":"image","source":{"type":"url"}}]}]),
        ),
        ("system", json!("-----BEGIN PRIVATE KEY-----")),
        ("system", json!(format!("lease-{}", "a".repeat(32)))),
    ] {
        let mut body = payload();
        body[name] = bad;
        assert!(project(&body, "/v1/messages").is_err(), "{name}");
    }
    assert!(!manifest().accepts_key("disposable-example-wrong"));
    assert!(manifest().accepts_key(KEY));
    assert!(Manifest::parse("codex", document().to_string().as_bytes()).is_err());
    let mut custom = document();
    custom["url"] = json!("https://example.invalid");
    assert!(Manifest::parse(PROVIDER, custom.to_string().as_bytes()).is_err());
}

#[test]
fn r98_delivery_requires_a_complete_expected_message_and_never_releases_a_key() {
    let head = json!({"id":"test","model":MODEL,"type":"message","role":"assistant","content":[],"stop_reason":"end_turn"});
    let response = format!(
        "event: message_start\ndata: {}\n\ndata: {}\n\ndata: {}\n\n",
        json!({"type":"message_start","message":head}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}),
        json!({"type":"message_stop"})
    );
    relay::verify_response(response.as_bytes(), true, MODEL, KEY).unwrap();
    relay::verify_response(head.to_string().as_bytes(), false, MODEL, KEY).unwrap();
    assert!(relay::verify_response(response.as_bytes(), true, "other", KEY).is_err());
    assert!(
        relay::verify_response(
            response.split("message_stop").next().unwrap().as_bytes(),
            true,
            MODEL,
            KEY
        )
        .is_err()
    );
    assert!(
        relay::verify_response(format!("{response}:{KEY}").as_bytes(), true, MODEL, KEY).is_err()
    );
    assert!(
        relay::verify_response(b"data: {\"type\":\"message_stop\"}\n", true, MODEL, KEY).is_err()
    );
}

pub(super) struct Fixture {
    root: tempfile::TempDir,
    owner: Arc<OrchestrationService>,
    state: Arc<Bound>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        TEST_ISSUERS.with(|slot| slot.replace(None));
    }
}

fn install_test_authority() {
    let signer = SigningKey::from_bytes(&[31; 32]);
    let pins=[PROVIDER,"codex","google-gemini","deepseek"].map(|id|json!({
        "provider":id,"issuer":"fixture","keyId":"test","publicKeyHex":hex::encode(signer.verifying_key().as_bytes()),
        "minimumGeneration":1,"revoked":false,"revokedInstances":[],"canGuaranteeRequestCharge":true
    }));
    TEST_ISSUERS.with(|slot| slot.replace(Some(json!(pins).to_string())));
}

fn provision(profile: &Path, provider: &str, manifest: &Value) {
    install_test_authority();
    let signer = SigningKey::from_bytes(&[31; 32]);
    let mut dir = profile.to_owned();
    for name in ["provider-login", provider, "accounts", "broker-alpha"] {
        dir.push(name);
        ensure_private_directory(&dir).unwrap();
    }
    let bytes = manifest.to_string();
    let payload=json!({"identity":{
        "issuer":"fixture","keyId":"test","provider":provider,"account":"one",
        "instance":"opaque","generation":1,"proofId":"proof"
    },"credentialSha256":contract::digest(bytes.as_bytes()),"validFromMs":0,"validUntilMs":i64::MAX}).to_string();
    let signature = signer.sign(&[IDENTITY_DOMAIN, payload.as_bytes()].concat());
    write_private_file(&dir.join("credential.json"), bytes.as_bytes()).unwrap();
    write_private_file(
        &dir.join("credential.proof.json"),
        json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
}

async fn fixture() -> Fixture {
    let program = std::env::current_exe().unwrap();
    fixture_for(&program, None, document()).await.0
}

async fn fixture_for(
    program: &Path,
    cli: Option<&Path>,
    document: Value,
) -> (Fixture, Option<Plan>) {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path();
    let provider = if matches!(
        document["protocol"].as_str(),
        Some(
            "taomni.gemini.generate.v1"
                | "taomni.gemini.stream.v1"
                | "taomni.gemini.dialog.v1"
                | "taomni.gemini.dialog.stream.v1"
        )
    ) {
        "google-gemini"
    } else if matches!(
        document["protocol"].as_str(),
        Some("taomni.deepseek.chat.v1" | "taomni.deepseek.chat.stream.v1")
    ) {
        "deepseek"
    } else if document["protocol"] == "taomni.responses.v1"
        || document["protocol"] == "taomni.responses.json.v1"
    {
        "codex"
    } else {
        PROVIDER
    };
    let manifest = Manifest::parse(provider, document.to_string().as_bytes()).unwrap();
    provision(profile, provider, &document);
    let owner = Arc::new(OrchestrationService::open_persistent(profile, "g").unwrap());
    let epoch = owner.vault_epoch();
    let mut req = json!({"generation":"g","provider":provider});
    let list = accounts::execute(
        &owner,
        "main",
        epoch,
        serde_json::from_value(req.clone()).unwrap(),
    )
    .unwrap();
    assert_eq!(list["items"][0]["modelBroker"], true);
    let bounded = document.get("allInRequestNanoUsd").is_some();
    if bounded {
        assert_eq!(
            list["items"][0]["ceiling"],
            if manifest.owner_turn() || manifest.buffered() {
                json!({"requestNanoUsd":"20","requests":1,"totalNanoUsd":"20"})
            } else {
                json!({"requestNanoUsd":"10","requests":2,"totalNanoUsd":"20"})
            }
        );
    } else {
        assert!(list["items"][0]["ceiling"].is_null());
    }
    req["activate"] =
        json!({"slotRef":list["items"][0]["slotRef"],"review":list["review"],"confirmed":true});
    accounts::execute(&owner, "main", epoch, serde_json::from_value(req).unwrap()).unwrap();
    let (claim,pin)=owner.commit(|s|{
        let now=now_ms();
        let scope=vec!["worktree:read".to_owned(),"model.request".to_owned()];
        let input=CreateRunParams{project_id:"fixture".into(),base_ref:"main".into(),objective:"review".into(),
            lead_agent:manifest.agent().into(),policy_ref:None};
        let (run,task,_)=s.create_scoped_plan("desktop-human",&input,&scope[1..],now)?;
        assert!(s.narrow_plan_scope(&run,&["worktree:read".into(),"model.request".into(),"worktree:write".into()]).is_err());
        s.narrow_plan_scope(&run,&scope)?;
        if manifest.gemini(){
            assert!(s.narrow_plan_scope(&run,&["worktree:read".into()]).is_err());
            for key in ["source:google-gemini","source:acp","source:codex"]{
                s.set_budget_policy(key,100,None,now)?;
            }
        }
        assert!(s.approve_or_cancel_plan(&run,"desktop-human","approve",None,None,None,now).is_err());
        let (tasks,_)=s.approve_or_cancel_plan(&run,"desktop-human","approve",Some("fixture"),Some("main"),Some(&scope),now)?;
        assert_eq!(tasks,1);
        s.set_budget_policy("account:one",100,None,now)?;
        s.conn.execute("UPDATE tasks SET spec_json=json_set(spec_json,'$.estimatedTurnNano',?2,'$.turnMode','strict') WHERE id=?1",
            rusqlite::params![task,if bounded{"19"}else{"20"}]).unwrap();
        assert!(billing_admission::claim(s,true,now)?.is_none());
        let reason:String=s.conn.query_row("SELECT reason FROM budget_blocks WHERE task_id=?1",[&task],|r|r.get(0)).unwrap();
        assert_eq!(reason,"orch.error.strictBudgetUnbounded");
        crate::orchestration::run_budget::configure(s,&format!("run:{run}"),100,&json!({"turnNano":"20","turnMode":if bounded{"strict"}else{"reserve"}}))?;
        let result=billing_admission::claim(s,true,now)?.unwrap();
        s.mark_dispatch_active(&result.0.dispatch_id,now)?;
        Ok(result)
    }).unwrap();
    let dispatch = claim.dispatch_id;
    let lease = owner
        .leases
        .issue(
            "worker",
            PrincipalRole::Worker,
            "g",
            owner.instance_id(),
            Some(claim.run_id.clone()),
            Some(dispatch.clone()),
            1,
            "cli",
            now_ms(),
        )
        .unwrap();
    let lease = write_private_lease_file(profile, &dispatch, &lease.token).unwrap();
    let (home, prepared) = billing_admission::launch(pin, async {
        let worktree = profile.join("source");
        let prepared = cli.map(|bin| {
            plan(
                profile,
                &dispatch,
                provider,
                program,
                Some(bin),
                &worktree,
                true,
            )
            .unwrap()
            .unwrap()
        });
        let home = provider_home::prepare(&provider_home::HomeContext {
            profile,
            dispatch: &dispatch,
            provider: provider,
            generation: "g",
            program,
            worktree: profile,
            read_only: true,
            network: false,
            resume: false,
        })
        .unwrap();
        (home, prepared)
    })
    .await;
    assert!(!home.join(".claude/.credentials.json").exists());
    assert!(!home.join(".codex/auth.json").exists());
    if manifest.responses() {
        assert!(home.join(".codex").is_dir());
    }
    let state = Arc::new(Bound {
        service: Arc::downgrade(&owner),
        epoch,
        run: claim.run_id,
        task: claim.task_id,
        dispatch,
        lease,
        manifest,
        stop: owner.model_reviews.child().unwrap(),
    });
    (Fixture { root, owner, state }, prepared)
}

impl Fixture {
    fn call(&self, window: &str, answer: Value) -> Result<Value> {
        execute(
            &self.owner,
            window,
            self.state.epoch,
            serde_json::from_value(json!({
                "generation":"g","dispatchId":self.state.dispatch,"answer":answer
            }))
            .unwrap(),
        )
    }
    fn approve(&self, view: &Value) -> Value {
        json!({"operationId":view["operationId"],"review":view["review"],"allow":true,
            "route":{"mode":"direct"},"key":KEY})
    }
}

#[tokio::test]
async fn r99_consent_is_personal_one_shot_and_bound_to_a_live_read_only_reservation() {
    let f = fixture().await;
    let (registration, answer) = review::request(f.state.clone(), prompt()).unwrap();
    assert!(review::request(f.state.clone(), prompt()).is_err());
    assert!(f.call("detached", Value::Null).is_err());
    let view = f.call("main", Value::Null).unwrap();
    assert_eq!(view["status"], "pending");
    assert_eq!(view["route"]["mode"], "settings");
    assert!(!view.to_string().contains(KEY));
    assert!(!view.to_string().contains("broker-alpha"));
    assert!(!view.to_string().contains("remove-me"));
    let allow = f.approve(&view);
    for (key, value) in [
        ("review", json!("old")),
        ("key", json!("unapproved-value")),
        (
            "route",
            json!({"mode":"custom","url":"http://u:p@localhost:9"}),
        ),
    ] {
        let mut bad = allow.clone();
        bad[key] = value;
        assert!(f.call("main", bad).is_err());
    }
    assert_eq!(f.call("main", allow.clone()).unwrap()["status"], "accepted");
    assert!(f.call("main", allow).is_err());
    let permit = answer.await.unwrap();
    assert!(permit.key.as_str() == KEY);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "sending");
    let pending = &registration.challenge;
    assert!(matches!(
        route::Choice::saved(&f.owner.store_guard().unwrap()).unwrap(),
        route::Choice::Settings
    ));
    let receipt = access::Receipt::issue(pending, &permit).unwrap();
    assert!(matches!(
        route::Choice::saved(&f.owner.store_guard().unwrap()).unwrap(),
        route::Choice::Direct
    ));
    drop(receipt);
    drop(registration);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let s = f.owner.store_guard().unwrap();
    for table in ["settings", "effects", "audit_log"] {
        let col = if table == "settings" {
            "value_json"
        } else if table == "effects" {
            "target_ref"
        } else {
            "result"
        };
        let found: bool = s
            .conn
            .query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE instr({col},?1)>0)"),
                [KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!found);
    }
}

#[tokio::test]
async fn r99_revoked_leases_authority_changes_and_cancel_close_outstanding_approvals() {
    for kind in ["lease", "budget", "grant", "proof", "vault", "deny"] {
        let f = fixture().await;
        let (reg, _) = review::request(f.state.clone(), prompt()).unwrap();
        let view = f.call("main", Value::Null).unwrap();
        match kind {
            "lease" => {
                f.owner.leases.revoke_for_dispatch(&f.state.dispatch);
            }
            "budget" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE budget_reservations SET state='released' WHERE dispatch_id=?1",
                        [&f.state.dispatch],
                    )
                    .unwrap();
            }
            "grant" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE grants SET revoked_at=17 WHERE dispatch_id=?1",
                        [&f.state.dispatch],
                    )
                    .unwrap();
            }
            "proof" => std::fs::remove_file(
                f.root
                    .path()
                    .join("provider-login/claude-code/accounts/broker-alpha/credential.proof.json"),
            )
            .unwrap(),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
                assert!(reg.challenge.abort.is_cancelled());
            }
            "deny" => {
                f.call("main",json!({"operationId":view["operationId"],"review":view["review"],"allow":false})).unwrap();
                assert!(reg.challenge.abort.is_cancelled());
            }
            _ => unreachable!(),
        }
        assert!(f.call("main", f.approve(&view)).is_err(), "{kind}");
    }
}

#[tokio::test]
async fn r99_canceled_and_racing_approvals_cannot_replace_a_saved_proxy() {
    for race in ["abort", "route", "late-sql-error", "listener-gone"] {
        let f = fixture().await;
        let (registration, answer) = review::request(f.state.clone(), prompt()).unwrap();
        let view = f.call("main", Value::Null).unwrap();
        if race == "listener-gone" {
            drop(answer);
            assert!(f.call("main", f.approve(&view)).is_err());
        } else {
            f.call("main", f.approve(&view)).unwrap();
            let permit = answer.await.unwrap();
            match race {
                "abort" => registration.challenge.abort.cancel(),
                "route" => route::Choice::Custom { url:"http://localhost:1234".into() }.save(&f.owner.store_guard().unwrap(),now_ms()).unwrap(),
                "late-sql-error" => f.owner.store_guard().unwrap().conn.execute_batch(
                    "CREATE TRIGGER reject_send BEFORE INSERT ON effects BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap(),
                _=>unreachable!()
            }
            assert!(access::Receipt::issue(&registration.challenge, &permit).is_err());
        }
        let store = f.owner.store_guard().unwrap();
        let saved = route::Choice::saved(&store).unwrap();
        if race == "route" {
            assert!(matches!(saved, route::Choice::Custom { .. }));
        } else {
            assert!(matches!(saved, route::Choice::Settings));
        }
        let count: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM effects WHERE kind='model.request'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[path = "hosted.rs"]
mod hosted;

#[tokio::test]
async fn r101_strict_turn_requires_the_issuer_bound_and_every_live_reservation() {
    let mut doc = document();
    doc["allInRequestNanoUsd"] = json!("10");
    let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, doc).await;
    let (reg, answer) = review::request(f.state.clone(), prompt()).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    f.call("main", f.approve(&view)).unwrap();
    let permit = answer.await.unwrap();
    let mut receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    assert!(receipt.finalize("other").is_err());
    receipt.finalize("confirmed").unwrap();
    assert!(receipt.finalize("failed").is_err());
    drop(reg);
    let (reg, answer) = review::request(f.state.clone(), prompt()).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    f.call("main", f.approve(&view)).unwrap();
    let permit = answer.await.unwrap();
    let mut receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    receipt.finalize("failed").unwrap();
    drop(reg);
    assert!(review::request(f.state.clone(), prompt()).is_err());
    f.state.current().unwrap();
    let changed=f.owner.store_guard().unwrap().conn.execute(
        "UPDATE budget_reservations SET reserved_nano='19' WHERE dispatch_id=?1 AND scope_key='account:one'",
        [&f.state.dispatch]).unwrap();
    assert_eq!(changed, 1);
    assert!(f.state.current().is_err());
}

#[path = "responses_tests.rs"]
mod responses_tests;

#[path = "responses_buffered_tests.rs"]
mod buffered_tests;

#[path = "limit_tests.rs"]
mod limit_tests;

#[path = "delivery_tests.rs"]
mod delivery_tests;

#[path = "deepseek_owner_tests.rs"]
mod deepseek_owner;

#[path = "gemini/tests.rs"]
mod gemini;
