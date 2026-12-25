use super::*;
use crate::mobile::auth::{Auth, DeviceCapabilities};
use crate::orchestration::approval::OperationPlan;
use crate::orchestration::automation_rt::TriggerRegistration;
use crate::orchestration::contract::CreateRunParams;
use crate::runtime::bootstrap::bootstrap;
use crate::runtime::paths::ProfilePaths;
use crate::runtime::profile::StartupMode;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::sync::Arc;

#[tokio::test]
async fn mobile_orchestration_enforces_capabilities_person_verify_offline_rejection_workspace_and_revocation()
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

    // 1. Observe succeeds.
    let r1 = http
        .get(format!("{base}/api/v1/orchestration/snapshot"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), 200);

    // 2. Approval denied when device lacks `approve` capability; offline approval rejected with 409.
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

    let r_nocap = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": hash,
            "decision": "allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_nocap.status(), 403);

    // 3. Grant `approve` + `operate`, verify `person_only` still requires recent person verification.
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
    let r_noverify = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": hash,
            "decision": "allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_noverify.status(), 403);

    rt.auth
        .lock()
        .unwrap()
        .record_person_verification(&device_id)
        .unwrap();
    let r_ok = http
        .post(format!("{base}/api/v1/orchestration/approve"))
        .bearer_auth(&token)
        .json(&json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": hash,
            "decision": "allow"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ok.status(), 200);

    // 4. CR-01: Workspace outside authorized roots is DENIED (403).
    let outside = dir.path().join("outside-repo");
    let r_out = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({ "action": "create", "targetDir": outside }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_out.status(), 403);
    assert!(!outside.exists());

    // 5. CR-01: Disallowed clone source outside authorized root is DENIED; existing directory is NEVER deleted on clone failure!
    let existing = authorized_root.join("precious-existing");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("keep.txt"), "precious-user-data").unwrap();
    let r_clone_exist = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "clone",
            "targetDir": existing,
            "repoUrl": "https://example.invalid/nonexistent.git"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_clone_exist.status(), 409);
    assert_eq!(
        std::fs::read_to_string(existing.join("keep.txt")).unwrap(),
        "precious-user-data"
    );

    let r_bad_src = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "clone",
            "targetDir": authorized_root.join("cloned-bad"),
            "repoUrl": format!("file://{}", dir.path().display())
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_bad_src.status(), 403);

    // 6. CR-01: Authorized create + verified commit checks HEAD, explicit file list, and author (never `git add -A`)!
    let ws = authorized_root.join("proj-a");
    let r_create = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({ "action": "create", "targetDir": ws }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_create.status(), 200);
    std::fs::write(ws.join("included.txt"), "ship-this\n").unwrap();
    std::fs::write(ws.join("secret.tmp"), "do-not-stage\n").unwrap();

    // Wrong HEAD rejected (409).
    let r_bad_head = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "commit",
            "targetDir": ws,
            "expectedHeadOid": "deadbeef",
            "files": ["included.txt"],
            "authorName": "Alice",
            "authorEmail": "alice@example.invalid",
            "commitMessage": "initial"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_bad_head.status(), 409);

    // Exact UNBORN HEAD + explicit file + explicit author commits ONLY `included.txt`, leaving `secret.tmp` untracked!
    let r_commit = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(&token)
        .json(&json!({
            "action": "commit",
            "targetDir": ws,
            "expectedHeadOid": "UNBORN",
            "files": ["included.txt"],
            "authorName": "Alice",
            "authorEmail": "alice@example.invalid",
            "commitMessage": "verified commit"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_commit.status(), 200);
    let committed_files =
        WorktreeManager::run_safe_git(&ws, &["show", "--pretty=", "--name-only", "HEAD"]).unwrap();
    assert_eq!(committed_files.trim(), "included.txt");

    // 7. CR-12: Real inbound raw-byte HMAC webhook ingress + replay dedupe + tamper rejection!
    let wh_secret = "super-secret-hook-key";
    state
        .core
        .orchestration
        .service()
        .commit(|s| {
            s.register_automation_trigger(
                &TriggerRegistration {
                    id: "wh-live".into(),
                    kind: "webhook".into(),
                    owner: "human".into(),
                    project_id: ws.to_string_lossy().into_owned(),
                    timezone: "UTC".into(),
                    schedule: "webhook".into(),
                    template_objective: "Webhook run".into(),
                    lead_agent: "Claude Code".into(),
                    base_ref: "main".into(),
                },
                now_ms(),
            )?;
            s.conn
                .execute(
                    "UPDATE automation_triggers SET config_json = json_set(config_json, '$.secret', ?2) WHERE id = ?1",
                    rusqlite::params!["wh-live", wh_secret],
                )
                .map_err(|e| crate::orchestration::scheduler::store_err("set wh secret", e))?;
            Ok(())
        })
        .unwrap();

    let raw_payload = br#"{"event":"push","branch":"main"}"#;
    let mut mac = Hmac::<Sha256>::new_from_slice(wh_secret.as_bytes()).unwrap();
    mac.update(raw_payload);
    let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    let ts_now = (now_ms() / 1000).to_string();

    // Tampered payload rejected (401).
    let r_tamper = http
        .post(format!("{base}/api/v1/orchestration/webhooks/wh-live"))
        .header("x-taomni-delivery", "deliv-1")
        .header("x-hub-signature-256", &sig)
        .header("x-taomni-timestamp", &ts_now)
        .body(b"{\"event\":\"push\",\"branch\":\"evil\"}".to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(r_tamper.status(), 401);

    // Valid raw bytes accepted, then duplicate delivery ID deduplicated!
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
    let wh1_json: Value = r_wh1.json().await.unwrap();
    assert!(wh1_json["outcome"]["createdRun"]["run_id"].is_string());

    let r_wh2 = http
        .post(format!("{base}/api/v1/orchestration/webhooks/wh-live"))
        .header("x-taomni-delivery", "deliv-1")
        .header("x-hub-signature-256", &sig)
        .header("x-taomni-timestamp", &ts_now)
        .body(raw_payload.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(r_wh2.status(), 200);
    let wh2_json: Value = r_wh2.json().await.unwrap();
    assert_eq!(wh2_json["outcome"], json!("skippedDuplicate"));

    // 8. CR-14: Non-loopback plaintext transport guard rejects LAN IP without TLS.
    let lan_addr: SocketAddr = "192.168.1.50:54321".parse().unwrap();
    assert!(require_trusted_transport(lan_addr, &HeaderMap::new()).is_err());
    let ts_addr: SocketAddr = "100.100.10.2:54321".parse().unwrap();
    assert!(require_trusted_transport(ts_addr, &HeaderMap::new()).is_ok());

    // 9. Device revocation immediately returns 401.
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
