//! Mobile orchestration route security, isolated Git commit, host clone/proxy, and transport tests
//! covering CR-01, CR-12, CR-14, R3-04, and R3-05.

use super::*;
use crate::mobile::auth::{Auth, DeviceCapabilities};
use crate::orchestration::approval::OperationPlan;
use crate::orchestration::contract::CreateRunParams;
use crate::orchestration::worktree_mgr::WorktreeManager;
use crate::runtime::bootstrap::bootstrap;
use crate::runtime::paths::ProfilePaths;
use crate::runtime::profile::StartupMode;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::sync::Arc;

async fn wait_commit(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    ws: &StdPath,
    generation: &str,
    id: &str,
) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(20),async {
        loop {
            let receipt:Value=http.post(format!("{base}/api/v1/orchestration/workspace")).bearer_auth(token).json(&json!({"action":"commit_status","targetDir":ws,"expectedGeneration":generation,"operationId":id})).send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
            if !matches!(receipt["status"].as_str(),Some("running"|"cancelling")){return receipt;}
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }).await.unwrap()
}

#[tokio::test]
async fn mobile_orchestration_enforces_r3_04_isolated_commit_host_clone_proxy_and_r3_05_transport_and_challenge()
 {
    let dir = tempfile::tempdir().unwrap();
    let boot = bootstrap(
        ProfilePaths::isolated(dir.path()),
        StartupMode::Headless,
        None,
        false,
    )
    .unwrap();
    let state = Arc::new(boot.state);
    let rt = Arc::new(crate::mobile::MobileRuntime::default());
    let authorized_root = dir.path().join("mobile-workspaces");
    std::fs::create_dir_all(&authorized_root).unwrap();
    rt.allow_workspace_root(authorized_root.clone());

    let mut auth = Auth::default();
    let code = auth.pairing_code();
    let paired = auth.pair("iPhone", &code, None, "127.0.0.1").unwrap();
    let device_id = paired["device_id"].as_str().unwrap().to_string();
    let token = paired["token"].as_str().unwrap().to_string();
    auth.set_capabilities(
        &device_id,
        DeviceCapabilities {
            observe: true,
            reply: false,
            approve: false,
            operate: false,
        },
    )
    .unwrap();
    *rt.auth.lock().unwrap() = auth;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let policy = crate::mobile::listener_policy::HostPolicy::load(dir.path(), port, false).unwrap();
    let svc = Service {
        core: crate::mobile::Core::Headless(state.clone()),
        hosts: Arc::new(std::sync::RwLock::new(policy)),
        runtime: rt.clone(),
        cancel: tokio_util::sync::CancellationToken::new(),
    };
    let svc_check = svc.clone();
    let app = crate::mobile::server::router(svc);
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await;
    });

    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1. Observe succeeds on loopback and exposes authorizedWorkspaceRoots (R3-13).
    let r1 = http
        .get(format!("{base}/api/v1/orchestration/snapshot"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), 200);
    let snap_val: Value = r1.json().await.unwrap();
    let orch_gen = snap_val["snapshot"]["generation"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        snap_val["authorizedWorkspaceRoots"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    );

    // 2. Approval setup + offline approval (409) + missing capability (403) + stale generation (409).
    let (run_id, task_id, disp_id) = state
        .core
        .orchestration
        .service()
        .commit(|s| {
            let (run_id, _) = s.create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "Mobile test".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            let (task_id, _, _) = s.create_task(
                &crate::orchestration::contract::CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Prod op".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "planOnly": false }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )?;
            let claim = s.claim_next(now_ms())?.unwrap();
            s.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
            Ok((run_id, task_id, claim.dispatch_id))
        })
        .unwrap();
    let (appr_id, hash, _) = state
        .core
        .orchestration
        .service()
        .commit(|s| {
            s.create_approval(
                &OperationPlan {
                    run_id: run_id.clone(),
                    task_id: task_id.clone(),
                    dispatch_id: disp_id.clone(),
                    target_id: "prod.table".into(),
                    command: "db.write".into(),
                    canonical_args: json!({}),
                    person_only: true,
                    owner_label: "main".into(),
                    preview: json!({"target":"prod.table"}),
                    expires_at_ms: Some(now_ms() + 60_000),
                },
                now_ms(),
            )
        })
        .unwrap();

    let r_offline = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": hash,
            "decision": "allow",
            "cachedOffline": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_offline.status(), 409);

    rt.auth
        .lock()
        .unwrap()
        .set_capabilities(
            &device_id,
            DeviceCapabilities {
                observe: true,
                reply: true,
                approve: true,
                operate: true,
            },
        )
        .unwrap();

    // R3-05: Stale generation on reconnect rejected (409)!
    let r_stale_gen = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "expectedGeneration": "old-gen",
            "previewHash": hash,
            "decision": "allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_stale_gen.status(), 409);

    // R3-05: Wrong target rejected (409)!
    let r_wrong_target = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "expectedGeneration": orch_gen,
            "expectedTargetId": "other.table",
            "previewHash": hash,
            "decision": "allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_wrong_target.status(), 409);

    // R3-05: Bare/bogus challenge CANNOT confirm person verification; must issue & consume single-use challenge!
    assert!(
        rt.auth
            .lock()
            .unwrap()
            .confirm_person_verification(&device_id, "bogus")
            .is_err()
    );
    let challenge = rt
        .auth
        .lock()
        .unwrap()
        .issue_person_verification_challenge(&device_id)
        .unwrap();
    rt.auth
        .lock()
        .unwrap()
        .confirm_person_verification(&device_id, &challenge)
        .unwrap();
    // Challenge is single-use: replaying fails!
    assert!(
        rt.auth
            .lock()
            .unwrap()
            .confirm_person_verification(&device_id, &challenge)
            .is_err()
    );

    let missing_target = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId":appr_id, "expectedRevision":1, "expectedOwnerLabel":"main",
            "expectedGeneration":orch_gen, "previewHash":hash, "decision":"allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_target.status(), 409);
    let r_ok = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "expectedGeneration": orch_gen,
            "expectedTargetId": "prod.table",
            "previewHash": hash,
            "decision": "allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ok.status(), 200);
    assert!(
        !rt.auth
            .lock()
            .unwrap()
            .take_recent_person_verification(&device_id, 300)
    );

    // 3. R3-04: Unconfigured remote clone URL AND client-supplied proxyUrl MUST BE REJECTED (403)!
    let r_unauth_remote = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "clone",
            "expectedGeneration": orch_gen,
            "targetDir": authorized_root.join("cloned-remote"),
            "repoUrl": "https://untrusted.example.com/evil/repo.git"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_unauth_remote.status(), 403);

    let r_client_proxy = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "clone",
            "expectedGeneration": orch_gen,
            "targetDir": authorized_root.join("cloned-proxy"),
            "repoUrl": "https://github.com/org/repo.git",
            "proxyUrl": "http://127.0.0.1:9999"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_client_proxy.status(), 403);

    // Existing workspace is never overwritten/deleted on clone failure (409).
    let existing = authorized_root.join("precious-existing");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("keep.txt"), "precious-user-data").unwrap();
    let r_clone_exist = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "clone",
            "expectedGeneration": orch_gen,
            "targetDir": existing,
            "repoUrl": "https://github.com/org/repo.git"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_clone_exist.status(), 409);
    assert_eq!(
        std::fs::read_to_string(existing.join("keep.txt")).unwrap(),
        "precious-user-data"
    );

    // 4. R3-04: Isolated literal commit MUST NOT commit pre-existing staged files AND MUST preserve them in real index!
    let ws = authorized_root.join("proj-a");
    let missing_generation = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({"action":"create","targetDir":ws}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_generation.status(), 409);
    assert!(!ws.exists());
    let r_create = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({ "action": "create", "targetDir": ws, "expectedGeneration":orch_gen }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_create.status(), 200);
    let inspect = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({"action":"inspect","targetDir":ws,"expectedGeneration":orch_gen}))
        .send()
        .await
        .unwrap();
    assert_eq!(inspect.status(), 200);
    assert_eq!(
        inspect.json::<serde_json::Value>().await.unwrap()["headOid"],
        "UNBORN"
    );
    std::fs::write(ws.join("included.txt"), "ship-this\n").unwrap();
    std::fs::write(ws.join("pre_staged.txt"), "user-staged-before-mobile\n").unwrap();
    std::fs::write(ws.join("untracked.tmp"), "do-not-stage\n").unwrap();
    // User already staged `pre_staged.txt` in the repo index before mobile commits `included.txt`!
    WorktreeManager::run_safe_git(&ws, &["add", "pre_staged.txt"]).unwrap();

    // Wildcard/pathspec magic rejected (403)!
    let r_glob = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "commit",
            "expectedGeneration": orch_gen,
            "targetDir": ws,
            "expectedHeadOid": "UNBORN",
            "files": ["*.txt"],
            "authorName": "Alice",
            "authorEmail": "alice@example.invalid",
            "commitMessage": "glob denied"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_glob.status(), 403);

    // Commit ONLY `included.txt`: verify commit diff has ONLY `included.txt`, AND `pre_staged.txt` remains staged!
    let operation_id = uuid::Uuid::new_v4().to_string();
    let r_commit = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "commit",
            "expectedGeneration": orch_gen,
            "targetDir": ws,
            "expectedHeadOid": "UNBORN",
            "files": ["included.txt"],
            "authorName": "Alice",
            "authorEmail": "alice@example.invalid",
            "commitMessage": "isolated commit", "operationId":operation_id
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_commit.status(), 200);
    let started: Value = r_commit.json().await.unwrap();
    assert_eq!(started["status"], "running");
    let receipt = wait_commit(&http, &base, &token, &ws, &orch_gen, &operation_id).await;
    assert_eq!(receipt["status"], "succeeded", "{receipt:?}");
    assert_eq!(receipt["result"]["committedFiles"], json!(["included.txt"]));
    let committed_files =
        WorktreeManager::run_safe_git(&ws, &["show", "--pretty=", "--name-only", "HEAD"]).unwrap();
    assert_eq!(committed_files.trim(), "included.txt");
    let still_staged =
        WorktreeManager::run_safe_git(&ws, &["diff", "--cached", "--name-only"]).unwrap();
    assert_eq!(
        still_staged.trim(),
        "pre_staged.txt",
        "pre-existing staged file must remain staged and NOT swept into mobile commit!"
    );

    // A legitimate concurrent desktop index lock must not be acquired or
    // removed by a second mobile operation. A selected staged version that
    // differs from both HEAD and the working file is also protected.
    let head = receipt["result"]["headOid"].as_str().unwrap();
    assert_eq!(receipt["publication"]["candidateHeadOid"], head);
    assert!(
        receipt["publication"]["indexAfterSha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64)
    );
    let lock = ws.join(".git/index.lock");
    std::fs::write(&lock, b"other Git owns this lock").unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let mut request = json!({"action":"commit","expectedGeneration":orch_gen,"targetDir":ws,"expectedHeadOid":head,"files":["pre_staged.txt"],"authorName":"Alice","authorEmail":"alice@example.invalid","commitMessage":"lock conflict","operationId":id});
    assert!(
        http.post(format!("{base}/api/v1/orchestration/workspace"))
            .bearer_auth(&token)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let blocked = wait_commit(&http, &base, &token, &ws, &orch_gen, &id).await;
    assert_eq!(blocked["error"], "index_conflict");
    assert_eq!(std::fs::read(&lock).unwrap(), b"other Git owns this lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::write(ws.join("pre_staged.txt"), "new working copy\n").unwrap();
    let id2 = uuid::Uuid::new_v4().to_string();
    request["operationId"] = json!(id2);
    assert!(
        http.post(format!("{base}/api/v1/orchestration/workspace"))
            .bearer_auth(&token)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let blocked = wait_commit(&http, &base, &token, &ws, &orch_gen, &id2).await;
    assert_eq!(blocked["error"], "index_conflict");
    assert_eq!(
        WorktreeManager::run_safe_git(&ws, &["rev-parse", "HEAD"]).unwrap(),
        head
    );
    assert_eq!(
        WorktreeManager::run_safe_git(&ws, &["show", ":pre_staged.txt"]).unwrap(),
        "user-staged-before-mobile"
    );

    // R20: production HTTP accepts only the pinned recipient, direction and generation.
    let orch = state.core.orchestration.service();
    let root = ws.canonicalize().unwrap();
    let (transfer_run, _, _) = orch
        .commit(|store| {
            store.create_plan(
                "human",
                &CreateRunParams {
                    project_id: root.to_str().unwrap().into(),
                    base_ref: "main".into(),
                    objective: "Continue review".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                now_ms(),
            )
        })
        .unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let offer = || {
        orch.execute(&actor,OrchestrationRequest{
        protocol:ORCHESTRATION_PROTOCOL_V1.into(),request_id:uuid::Uuid::new_v4().to_string(),
        command:"handover.decide".into(),
        params:json!({"_deviceEpoch":0,"decision":"offer","deviceId":device_id,"runId":transfer_run,"targetDir":root}),
    })
    };
    let offered = offer();
    assert!(offered.ok, "{offered:?}");
    let mut body = json!({"action":"handover_accept","targetDir":root,"runId":transfer_run,
        "handoverId":offered.result.unwrap()["id"],"expectedGeneration":"old-gen"});
    let endpoint = format!("{base}/api/v1/orchestration/workspace");
    assert_eq!(
        http.post(&endpoint)
            .bearer_auth(&token)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    body["expectedGeneration"] = json!(orch_gen);
    let other_token = {
        let mut auth = rt.auth.lock().unwrap();
        let code = auth.pairing_code();
        let other = auth.pair("Other phone", &code, None, "127.0.0.1").unwrap();
        auth.set_capabilities(
            other["device_id"].as_str().unwrap(),
            DeviceCapabilities {
                observe: true,
                operate: true,
                reply: false,
                approve: false,
            },
        )
        .unwrap();
        other["token"].as_str().unwrap().to_string()
    };
    let other_snapshot: Value = http
        .get(format!("{base}/api/v1/orchestration/snapshot"))
        .bearer_auth(&other_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let row = other_snapshot["snapshot"]["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == transfer_run)
        .unwrap();
    assert!(row["mobileHandover"].is_null());
    for (bearer, visible) in [(&token, true), (&other_token, false)] {
        let result: Value = http
            .get(format!("{base}/api/v1/orchestration/events"))
            .query(&[("generation", orch_gen.as_str())])
            .bearer_auth(bearer)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        let ticket = body["handoverId"].as_str().unwrap();
        assert_eq!(result["events"].to_string().contains(ticket), visible);
    }
    assert_eq!(
        http.post(&endpoint)
            .bearer_auth(&other_token)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    let accepted = http
        .post(&endpoint)
        .bearer_auth(&token)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status(), 200);
    let receipt: Value = accepted.json().await.unwrap();
    assert_eq!(receipt["state"], "accepted");
    assert_eq!(receipt["id"], body["handoverId"]);
    let replay: Value = http
        .post(&endpoint)
        .bearer_auth(&token)
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(replay, receipt);
    let second = offer();
    assert!(second.ok, "{second:?}");
    body["handoverId"] = second.result.unwrap()["id"].clone();
    rt.auth
        .lock()
        .unwrap()
        .set_capabilities(
            &device_id,
            DeviceCapabilities {
                observe: true,
                operate: false,
                reply: true,
                approve: true,
            },
        )
        .unwrap();
    assert_eq!(
        http.post(&endpoint)
            .bearer_auth(&token)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    // Simulate unavailable SQLite cleanup. A new capability grant must not
    // make the pending receipt from the previous epoch usable again.
    rt.auth
        .lock()
        .unwrap()
        .set_capabilities(
            &device_id,
            DeviceCapabilities {
                observe: true,
                operate: true,
                approve: true,
                reply: true,
            },
        )
        .unwrap();
    assert_eq!(
        http.post(&endpoint)
            .bearer_auth(&token)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    orch.commit(|store| store.revoke_mobile_handovers(&device_id, now_ms()))
        .unwrap();

    // 5. R3-05: Transport trust rejects LAN AND even CGNAT 100.64/10 when host TLS listener is false,
    //    and rejects spoofed headers; allows only loopback or host-verified TLS listener!
    let lan_addr: SocketAddr = "192.168.1.50:54321".parse().unwrap();
    let ts_addr: SocketAddr = "100.100.10.2:54321".parse().unwrap();
    let lo_addr: SocketAddr = "127.0.0.1:54321".parse().unwrap();
    assert!(require_trusted_transport(&svc_check, lan_addr).is_err());
    assert!(require_trusted_transport(&svc_check, ts_addr).is_err());
    assert!(require_trusted_transport(&svc_check, lo_addr).is_ok());
    rt.set_tls_verified_listener(true);
    assert!(require_trusted_transport(&svc_check, ts_addr).is_ok());
    rt.set_tls_verified_listener(false);

    // 6. Webhook raw-byte HMAC ingress + dedupe.
    let wh_secret = "super-secret-hook-key";
    let vault = &state.core.vault;
    // Bootstrap also guards sensitive operations with the plugin service lease.
    state
        .plugins
        .initialize_vault(vault, "Webhook-test-only-2026!")
        .unwrap();
    let reference = vault
        .put("orchestration-webhook", "integration", wh_secret)
        .unwrap()
        .reference;
    let actor =
        crate::orchestration::contract::AuthenticatedPrincipal::desktop_human("main", now_ms());
    let funded = state.core.orchestration.service().execute(
        &actor,
        crate::orchestration::contract::OrchestrationRequest {
            request_id: "webhook-test-budget".into(),
            command: "budget.set".into(),
            protocol: crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1.into(),
            params: json!({"scopeKey":"trigger:wh-live","limitNano":"1000000"}),
        },
    );
    assert!(funded.ok, "{funded:?}");
    let registered = state.core.orchestration.service().execute(
        &actor,
        crate::orchestration::contract::OrchestrationRequest {
            request_id: "webhook-test".into(),
            command: "trigger.register".into(),
            protocol: crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1.into(),
            params: json!({"id":"wh-live","kind":"webhook","projectId":ws,"baseRef":"main",
              "templateObjective":"Webhook run","leadAgent":"Claude Code","timezone":"UTC",
              "schedule":"webhook","secretRef":reference,"estimatedTurnNano":"1000","turnMode":"strict"}),
        },
    );
    assert!(registered.ok, "{registered:?}");
    state
        .core
        .orchestration
        .service()
        .with_store(|s| {
            let cfg: String = s
                .conn
                .query_row(
                    "SELECT config_json FROM automation_triggers WHERE id='wh-live'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            assert!(cfg.contains(&reference));
            assert!(!cfg.contains(wh_secret));
            Ok(())
        })
        .unwrap();

    let sent_at = now_ms() / 1000;
    let raw_payload = serde_json::to_vec(
        &json!({"triggerId":"wh-live","deliveryId":"deliv-1","sentAtSec":sent_at,"event":"push"}),
    )
    .unwrap();
    let mut mac = Hmac::<Sha256>::new_from_slice(wh_secret.as_bytes()).unwrap();
    mac.update(&raw_payload);
    let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    let ts_now = sent_at.to_string();

    state.plugins.lock_vault(vault).unwrap();
    let locked = http
        .post(format!("{base}/api/v1/orchestration/webhooks/wh-live"))
        .header("x-taomni-delivery", "deliv-1")
        .header("x-hub-signature-256", &sig)
        .header("x-taomni-timestamp", &ts_now)
        .body(raw_payload.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(locked.status(), 401);
    state
        .plugins
        .unlock_vault(vault, "Webhook-test-only-2026!")
        .unwrap();
    let r_wh1 = http
        .post(format!("{base}/api/v1/orchestration/webhooks/wh-live"))
        .header("x-taomni-delivery", "deliv-1")
        .header("x-hub-signature-256", &sig)
        .header("x-taomni-timestamp", &ts_now)
        .body(raw_payload.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(r_wh1.status(), 200);
    let r_wh2 = http
        .post(format!("{base}/api/v1/orchestration/webhooks/wh-live"))
        .header("x-taomni-delivery", "deliv-1")
        .header("x-hub-signature-256", &sig)
        .header("x-taomni-timestamp", &ts_now)
        .body(raw_payload.to_vec())
        .send()
        .await
        .unwrap();
    let wh2_json: Value = r_wh2.json().await.unwrap();
    assert_eq!(wh2_json["outcome"], json!("skippedDuplicate"));
    let renamed = http
        .post(format!("{base}/api/v1/orchestration/webhooks/wh-live"))
        .header("x-taomni-delivery", "different-delivery")
        .header("x-hub-signature-256", &sig)
        .header("x-taomni-timestamp", &ts_now)
        .body(raw_payload.clone())
        .send()
        .await
        .unwrap();
    assert!(!renamed.status().is_success());

    // 7. Device revocation immediately returns 401.
    rt.auth.lock().unwrap().revoke(&device_id).unwrap();
    let r_revoked = http
        .get(format!("{base}/api/v1/orchestration/snapshot"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(r_revoked.status(), 401);

    server_task.abort();
}
